//! The browser transport: one `fetch` with no ambient cookies, and a cancellable body stream.

use std::pin::Pin;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_contracts::rt::BoxFut;
use futures_util::Stream;
use js_sys::{Array, Promise, Reflect, Uint8Array};
use url::Url;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, Headers as JsHeaders, ReadableStreamDefaultReader, Request as JsRequest,
    RequestCredentials, RequestInit, RequestMode, RequestRedirect, Response as JsResponse,
};

use super::stream::{BodyStream, Transport, TransportRequest};
use super::types::Headers;

pub(super) struct WebTransport;

impl Transport for WebTransport {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async move { send(request).await })
    }
}

/// Aborts the fetch when dropped, so dropping the future or the body stream cancels the request.
pub(super) struct AbortOnDrop(AbortController);

impl AbortOnDrop {
    fn new() -> Result<Self, CoreError> {
        AbortController::new()
            .map(Self)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "the browser cannot create an abort controller"))
    }

    fn signal(&self) -> web_sys::AbortSignal {
        self.0.signal()
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn send(request: TransportRequest) -> Result<BodyStream, CoreError> {
    let controller = AbortOnDrop::new()?;
    let headers = JsHeaders::new()
        .map_err(|_| CoreError::new(ErrorCode::Internal, "the browser cannot create request headers"))?;
    for (name, value) in request.headers.iter() {
        if matches!(name, "user-agent" | "cookie" | "cookie2" | "host") {
            // Browsers never allow changing the user agent, and this client never sends ambient cookies.
            continue;
        }
        headers.append(name, value).map_err(|_| {
            CoreError::new(ErrorCode::InvalidInput, "the browser refused a request header")
        })?;
    }
    let init = RequestInit::new();
    init.set_method(request.method.as_str());
    init.set_headers_headers(&headers);
    init.set_credentials(RequestCredentials::Omit);
    init.set_mode(RequestMode::Cors);
    if matches!(&request.service, Service::Widget(_)) {
        // A widget cannot see a redirect before the browser has already followed it.
        init.set_redirect(RequestRedirect::Error);
    } else {
        // Fetch hides intermediate redirects; the browser still strips credentials across origins and blocks
        // mixed content, and cookies are omitted above.
        init.set_redirect(RequestRedirect::Follow);
    }
    let signal = controller.signal();
    init.set_signal(Some(&signal));
    if !request.body.is_empty() {
        let bytes: Uint8Array = request.body.as_bytes().into();
        init.set_body_opt_u8_array(Some(&bytes));
    }
    let js_request = JsRequest::new_with_str_and_init(request.url.as_str(), &init)
        .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "the browser refused this request"))?;
    let promise = fetch_promise(&js_request)?;
    let response_value = JsFuture::from(promise)
        .await
        .map_err(|error| map_js_error(&error))?;
    let response: JsResponse = response_value
        .dyn_into()
        .map_err(|_| browser_error("the browser returned an unexpected response"))?;
    let status = response.status();
    let response_url = Url::parse(&response.url()).unwrap_or_else(|_| request.url.clone());
    let mut response_headers = Headers::new();
    let js_headers = response.headers();
    for item in js_headers.entries() {
        let item = item.map_err(|_| browser_error("the browser returned unreadable headers"))?;
        let pair: Array = item
            .dyn_into()
            .map_err(|_| browser_error("the browser returned unreadable headers"))?;
        let name: JsValue = pair.get(0);
        let value: JsValue = pair.get(1);
        let name = name.as_string().unwrap_or_default();
        let value = value.as_string().unwrap_or_default();
        if !name.is_empty() {
            response_headers.append(name, value);
        }
    }
    let content_length = response_headers
        .get("content-length")
        .and_then(|value| value.parse::<u64>().ok());
    let chunks: Pin<Box<dyn Stream<Item = Result<Vec<u8>, CoreError>> + 'static>> =
        match response.body() {
            Some(body) => {
                let reader: ReadableStreamDefaultReader = body
                    .get_reader()
                    .dyn_into()
                    .map_err(|_| browser_error("the browser cannot read the response"))?;
                Box::pin(futures_util::stream::unfold(
                    (reader, false),
                    |(reader, finished)| async move {
                        if finished {
                            return None;
                        }
                        match JsFuture::from(reader.read()).await {
                            Ok(value) => {
                                let done = Reflect::get(&value, &JsValue::from_str("done"))
                                    .ok()
                                    .and_then(|flag| flag.as_bool())
                                    .unwrap_or(false);
                                if done {
                                    return None;
                                }
                                let chunk = Reflect::get(&value, &JsValue::from_str("value"))
                                    .unwrap_or(JsValue::UNDEFINED);
                                match chunk.dyn_into::<Uint8Array>() {
                                    Ok(bytes) => Some((
                                        Ok::<Vec<u8>, CoreError>(bytes.to_vec()),
                                        (reader, false),
                                    )),
                                    Err(_) => Some((
                                        Err(CoreError::new(
                                            ErrorCode::Corrupt,
                                            "the browser returned an unreadable response chunk",
                                        )),
                                        (reader, true),
                                    )),
                                }
                            }
                            Err(_) => Some((
                                Err(CoreError::new(
                                    ErrorCode::Offline,
                                    "the response body could not be read",
                                )),
                                (reader, true),
                            )),
                        }
                    },
                ))
            }
            None => Box::pin(futures_util::stream::empty::<Result<Vec<u8>, CoreError>>()),
        };
    let mut stream = BodyStream::with_length(
        status,
        response_url,
        response_headers,
        content_length,
        chunks,
    );
    stream.set_abort(controller);
    Ok(stream)
}

fn fetch_promise(request: &JsRequest) -> Result<Promise, CoreError> {
    if let Some(window) = web_sys::window() {
        return Ok(window.fetch_with_request(request));
    }
    let global = js_sys::global();
    if let Ok(worker) = global.dyn_into::<web_sys::WorkerGlobalScope>() {
        return Ok(worker.fetch_with_request(request));
    }
    Err(browser_error("browser fetch is not available"))
}

fn map_js_error(error: &JsValue) -> CoreError {
    let name = Reflect::get(error, &JsValue::from_str("name"))
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_default();
    if name == "AbortError" {
        CoreError::new(ErrorCode::Cancelled, "the request was cancelled")
    } else {
        CoreError::new(
            ErrorCode::BlockedByBrowser,
            "the browser blocked or could not complete the request",
        )
    }
}

fn browser_error(message: &str) -> CoreError {
    CoreError::new(ErrorCode::Internal, message)
}
