//! Reading a Subsonic reply and turning server errors into core errors.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_net::http::Response;

use crate::model::{Envelope, Reply};

const NOT_SUBSONIC: &str = "not a Subsonic server";

pub(crate) fn parse_reply(response: &Response, id: SourceId) -> Result<Reply, CoreError> {
    let envelope: Envelope = match serde_json::from_slice(&response.body) {
        Ok(envelope) => envelope,
        Err(_) => {
            if looks_like_html(response) {
                return Err(not_subsonic(id));
            }
            if serde_json::from_slice::<serde_json::Value>(&response.body).is_ok() {
                return Err(not_subsonic(id));
            }
            return Err(CoreError::new(ErrorCode::Corrupt, "the server sent invalid JSON").from_source(id));
        }
    };
    let reply = envelope.response;
    if reply.status.eq_ignore_ascii_case("ok") {
        return Ok(reply);
    }
    if let Some(error) = &reply.error {
        return Err(subsonic_error(error.code, id));
    }
    Err(CoreError::new(ErrorCode::Internal, "the server did not answer with success").from_source(id))
}

pub(crate) fn invalid_address(id: SourceId) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "the server address is not valid").from_source(id)
}

pub(crate) fn is_not_subsonic(error: &CoreError) -> bool {
    error.message == NOT_SUBSONIC
}

fn looks_like_html(response: &Response) -> bool {
    let content_type = response.headers.get("content-type").unwrap_or("").to_ascii_lowercase();
    if content_type.contains("html") || content_type.contains("xhtml") {
        return true;
    }
    let first = response
        .body
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace());
    if !first.is_some_and(|byte| byte == b'<') {
        return false;
    }
    let text = String::from_utf8_lossy(&response.body).to_ascii_lowercase();
    text.contains("<html") || text.contains("<!doctype") || text.contains("<head") || text.contains("<body")
}

fn not_subsonic(id: SourceId) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, NOT_SUBSONIC).from_source(id)
}

fn subsonic_error(code: i32, id: SourceId) -> CoreError {
    let (error_code, message) = match code {
        40 | 43 => (ErrorCode::Unauthorized, "wrong username or password"),
        41 => (
            ErrorCode::Unauthorized,
            "token authentication is not supported for this user",
        ),
        42 => (ErrorCode::Unauthorized, "the server does not support this login method"),
        44 => (ErrorCode::Unauthorized, "the API key is not valid"),
        20 | 30 => (ErrorCode::Unsupported, "the server's Subsonic API version is too old"),
        50 | 60 => (ErrorCode::PermissionDenied, "the user may not do that on this server"),
        70 => (ErrorCode::NotFound, "the server does not have that item"),
        10 => (ErrorCode::InvalidInput, "the server says a required parameter is missing"),
        _ => (ErrorCode::Internal, "the server reported an error"),
    };
    CoreError::new(error_code, message).from_source(id)
}
