//! Finds a cover online for an album or song.

mod deezer;
mod itunes;
mod matching;
mod musicbrainz;

use std::io::Cursor;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use image::{ImageFormat, ImageReader, Limits};
use serde::de::DeserializeOwned;
use url::Url;

use crate::http::{Net, Request, Retry};

/// Largest picture accepted from a service or a saved link.
pub const MAX_PICTURE_BYTES: u64 = 16 * 1024 * 1024;
/// A cover must be at least this wide and high.
pub const MIN_PICTURE_SIDE: u32 = 500;

const MAX_PICTURE_SIDE: u32 = 8192;
const MAX_JSON_BYTES: u64 = 2 * 1024 * 1024;
const REQUEST_TIMEOUT_MS: u32 = 15_000;

/// The services asked for a cover, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverService {
    CoverArtArchive,
    ITunes,
    Deezer,
}

/// What a cover is looked up for. Only these names and the year leave the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub artist: String,
    pub album: String,
    pub title: String,
    pub year: Option<u16>,
    pub mbid: Option<String>,
    /// Length of the song, used when the tag only names a channel.
    pub duration_ms: Option<u32>,
}

impl Wanted {
    /// An album when there is one; otherwise the song itself.
    pub(crate) fn subject(&self) -> &str {
        if self.album.trim().is_empty() {
            &self.title
        } else {
            &self.album
        }
    }
}

/// One picture that fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub url: String,
    pub service: CoverService,
}

/// Looks for missing covers. One request at a time, all through `Net` with `Service::Art`.
pub struct CoverSearch {
    net: Arc<Net>,
}

impl CoverSearch {
    pub fn new(net: Arc<Net>) -> Self {
        Self { net }
    }

    /// Cover Art Archive by MusicBrainz id, then iTunes, then Deezer. The first good answer ends the search.
    pub async fn find(&self, wanted: &Wanted) -> Result<Option<Found>, CoreError> {
        let mut first_error: Option<CoreError> = None;
        match musicbrainz::find(&self.net, wanted).await {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(error) if error.code == ErrorCode::NotFound => {}
            Err(error) => first_error = Some(error),
        }
        match itunes::find(&self.net, wanted).await {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(error) if error.code == ErrorCode::NotFound => {}
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match deezer::find(&self.net, wanted).await {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(error) if error.code == ErrorCode::NotFound => {}
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(None),
        }
    }
}

/// Loads a saved found cover through `Net`. The link must be https and answer with a picture.
pub async fn load_picture(net: &Net, link: &str) -> Result<Vec<u8>, CoreError> {
    let url = picture_url(link)?;
    load_picture_url(net, url).await
}

pub(crate) fn picture_url(link: &str) -> Result<Url, CoreError> {
    let url = parse_url(link)?;
    if url.scheme() != "https" {
        return Err(invalid("a cover link must be an https address"));
    }
    Ok(url)
}

pub(crate) fn parse_url(text: &str) -> Result<Url, CoreError> {
    let url = Url::parse(text).map_err(|_| invalid("the service address is not valid"))?;
    if url.host_str().is_none() {
        return Err(invalid("the service address has no host"));
    }
    Ok(url)
}

pub(crate) async fn get_json<T: DeserializeOwned>(net: &Net, url: Url) -> Result<T, CoreError> {
    let request = request(url, MAX_JSON_BYTES);
    let response = net.send(request).await?;
    response.json()
}

async fn load_picture_url(net: &Net, url: Url) -> Result<Vec<u8>, CoreError> {
    let request = request(url, MAX_PICTURE_BYTES);
    let response = net.send(request).await?;
    let kind = response.headers.get("content-type").unwrap_or("").to_ascii_lowercase();
    if !kind.starts_with("image/") {
        return Err(invalid("the link does not point to a picture"));
    }
    if response.body.is_empty() {
        return Err(invalid("the picture is empty"));
    }
    Ok(response.body)
}

fn request(url: Url, max_bytes: u64) -> Request {
    let mut request = Request::get(url, Service::Art);
    request.headers.insert("user-agent", user_agent());
    request.timeout_ms = REQUEST_TIMEOUT_MS;
    request.retry = Retry::NONE;
    request.max_bytes = Some(max_bytes);
    request
}

fn user_agent() -> String {
    format!("Aurestia/{}", env!("CARGO_PKG_VERSION"))
}

pub(crate) async fn found_if_picture(
    net: &Net,
    url: Url,
    service: CoverService,
) -> Result<Option<Found>, CoreError> {
    if url.scheme() != "https" {
        return Ok(None);
    }
    let link = url.to_string();
    match load_picture_url(net, url).await {
        Ok(bytes) => Ok(picture_ok(&bytes).then_some(Found { url: link, service })),
        Err(error) if matches!(error.code, ErrorCode::NotFound | ErrorCode::InvalidInput) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether the bytes are a picture of at least 500 px that is square within 10 %.
pub(crate) fn picture_ok(bytes: &[u8]) -> bool {
    let Ok(reader) = ImageReader::new(Cursor::new(bytes)).with_guessed_format() else {
        return false;
    };
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)
    ) {
        return false;
    }
    let mut reader = reader;
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    reader.limits(limits);
    let Ok((width, height)) = reader.into_dimensions() else {
        return false;
    };
    width >= MIN_PICTURE_SIDE
        && height >= MIN_PICTURE_SIDE
        && u64::from(width.abs_diff(height)) * 10 <= u64::from(width.max(height))
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}
