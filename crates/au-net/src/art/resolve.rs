//! Resolve one page to one image. A second page is never followed as if it were another pasted link.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::ArtProblem::{self, Blocked, NotAnImage, NotFound, Offline, TooLarge};
use au_contracts::platform::Service;
use serde_json::Value;
use url::{Host, Url};

use super::{ArtLoader, IMAGE_BYTES, html};
use crate::http::{Request, Response, Retry, is_public_ip};

const PAGE_BYTES: u64 = 2 * 1024 * 1024;
const APP: &str = concat!("Aurestia/", env!("CARGO_PKG_VERSION"));

pub(super) struct Resolved {
    pub response: Response,
    pub page: Option<String>,
}

fn checked(url: Url) -> Result<Url, ArtProblem> {
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return Err(Blocked);
    }
    let public = match url.host() {
        Some(Host::Ipv4(ip)) => is_public_ip(ip.into()),
        Some(Host::Ipv6(ip)) => is_public_ip(ip.into()),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            !name.is_empty() && name != "localhost" && !name.ends_with(".localhost") && !name.ends_with(".local")
        }
        None => false,
    };
    public.then_some(url).ok_or(Blocked)
}

pub(super) fn parse(link: &str) -> Result<Url, ArtProblem> {
    checked(Url::parse(link).map_err(|_| Blocked)?)
}

fn join(base: &Url, link: &str) -> Result<Url, ArtProblem> {
    let url = checked(base.join(link).map_err(|_| Blocked)?)?;
    if link.trim().is_empty() || (base.scheme() == "https" && url.scheme() != "https") {
        return Err(Blocked);
    }
    Ok(url)
}

fn problem(error: CoreError) -> ArtProblem {
    match error.code {
        ErrorCode::Offline | ErrorCode::Timeout => Offline,
        ErrorCode::NotFound => NotFound,
        ErrorCode::InvalidInput if error.message == "the response body exceeds the size limit" => TooLarge,
        _ => Blocked,
    }
}

fn zerochan(url: &Url) -> bool {
    matches!(url.host_str(), Some("zerochan.net" | "www.zerochan.net"))
}

fn request(url: Url, max: u64, etag: Option<&str>, user: &str) -> Request {
    let agent = if zerochan(&url)
        && url.scheme() == "https"
        && url.port().is_none()
        && !user.is_empty()
        && user.len() <= 64
        && user.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        format!("{APP} - {user}")
    } else {
        APP.to_owned()
    };
    let mut req = Request::get(url, Service::Art);
    req.headers.insert("user-agent", agent);
    if let Some(tag) = etag {
        req.headers.insert("if-none-match", tag);
    }
    req.public_only = true;
    req.retry = Retry::NONE;
    req.max_bytes = Some(max);
    req
}

impl ArtLoader {
    pub(super) async fn fetch(&self, url: Url, max: u64, etag: Option<&str>) -> Result<Response, ArtProblem> {
        // Fetch forbids setting the User-Agent. Only the relay can make a compliant API request.
        let relay_only =
            cfg!(target_family = "wasm") && (zerochan(&url) || url.host_str() == Some("arknights.wiki.gg"));
        if !relay_only {
            let req = request(url.clone(), max, etag, &self.config.zerochan_user);
            match self.net.send(req).await {
                Err(error) if error.code == ErrorCode::BlockedByBrowser => {}
                result => return result.map_err(problem),
            }
        }
        let relay = self.config.relay.as_ref().ok_or(Blocked)?;
        let mut proxy = join(relay, "/proxy/art")?;
        proxy.query_pairs_mut().append_pair("url", url.as_str());
        let mut response = self.net.send(request(proxy, max, etag, "")).await.map_err(problem)?;
        // Relative links belong to the original page, never to the proxy.
        response.url = url;
        Ok(response)
    }

    pub(super) async fn resolve(&self, link: &str) -> Result<Resolved, ArtProblem> {
        let page = parse(link)?;
        let id = page.path().trim_matches('/');
        let image = if zerochan(&page) && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            let api = parse(&format!("https://www.zerochan.net/{id}?json"))?;
            let response = self.fetch(api, PAGE_BYTES, None).await?;
            let data: Value = response.json().map_err(|_| NotAnImage)?;
            join(&response.url, data["full"].as_str().ok_or(NotFound)?)?
        } else if let Some((title, endpoint)) = wiki(&page) {
            match self.wiki_image(endpoint.clone(), &title).await {
                Ok(image) => image,
                Err(NotFound | NotAnImage) => {
                    let html = self.fetch(page.clone(), PAGE_BYTES, None).await?;
                    let edit = html::metadata(&html.body)?.edit_uri.ok_or(NotFound)?;
                    let mut api = join(&html.url, &edit)?;
                    api.set_query(None);
                    if api == endpoint {
                        return Err(NotFound);
                    }
                    self.wiki_image(api, &title).await?
                }
                Err(other) => return Err(other),
            }
        } else {
            let response = self.fetch(page, IMAGE_BYTES, None).await?;
            if image::guess_format(&response.body).is_ok() {
                return Ok(Resolved { response, page: None });
            }
            if response.body.len() as u64 > PAGE_BYTES {
                return Err(NotAnImage);
            }
            let target = html::metadata(&response.body)?.image.ok_or(NotAnImage)?;
            join(&response.url, &target)?
        };
        Ok(Resolved {
            response: self.fetch(image, IMAGE_BYTES, None).await?,
            page: Some(link.to_owned()),
        })
    }

    async fn wiki_image(&self, mut api: Url, title: &str) -> Result<Url, ArtProblem> {
        api.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("titles", title)
            .append_pair("prop", "imageinfo")
            .append_pair("iiprop", "url|size|mime")
            .append_pair("format", "json");
        let response = self.fetch(api, PAGE_BYTES, None).await?;
        let data: Value = response.json().map_err(|_| NotAnImage)?;
        let pages = data["query"]["pages"].as_object().ok_or(NotFound)?;
        let link = pages
            .values()
            .find_map(|p| p["imageinfo"][0]["url"].as_str())
            .ok_or(NotFound)?;
        join(&response.url, link)
    }
}

fn wiki(page: &Url) -> Option<(String, Url)> {
    let mut api = page.clone();
    api.set_query(None);
    api.set_fragment(None);
    if let Some((_, title)) = page.query_pairs().find(|(k, v)| k == "title" && v.starts_with("File:")) {
        return Some((title.into_owned(), api.join("api.php").ok()?));
    }
    let (base, name) = page.path().rsplit_once("/wiki/")?;
    // Form decoding also treats '+' and '&' specially, which they aren't in a path.
    let encoded = format!("title={}", name.replace('+', "%2B").replace('&', "%26"));
    let title = url::form_urlencoded::parse(encoded.as_bytes()).next()?.1.into_owned();
    if !title.starts_with("File:") {
        return None;
    }
    api.set_path(&format!("{base}/api.php"));
    Some((title, api))
}
