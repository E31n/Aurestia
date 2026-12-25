//! Favourites. Jellyfin has no star rating for music, so `set_rating` stays unsupported.

use au_contracts::error::{CoreError, ErrorCode};
use au_net::http::Method;

use crate::JellyfinProvider;
use crate::invalid;

pub(crate) async fn set_liked(provider: &JellyfinProvider, item: &str, liked: bool) -> Result<(), CoreError> {
    let id = provider.id;
    let item = item.trim();
    if item.is_empty() {
        return Err(invalid(id, "empty Jellyfin item"));
    }
    let auth = provider.auth_info().await?;
    let mut url = provider.url_for(&["UserFavoriteItems", item])?;
    url.query_pairs_mut().append_pair("userId", &auth.user_id);
    let method = if liked { Method::Post } else { Method::Delete };
    provider.send_no_body(method, url, &auth.token).await
}

pub(crate) async fn set_rating(
    provider: &JellyfinProvider,
    _item: &str,
    _rating: Option<u8>,
) -> Result<(), CoreError> {
    Err(CoreError::new(ErrorCode::Unsupported, "Jellyfin has no star rating for music").from_source(provider.id))
}
