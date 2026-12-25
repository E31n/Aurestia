//! Likes and ratings.

use au_contracts::error::CoreError;

use crate::SubsonicProvider;

pub(crate) async fn set_liked(provider: &SubsonicProvider, item: &str, liked: bool) -> Result<(), CoreError> {
    let method = if liked { "star" } else { "unstar" };
    provider.api_json(method, &[("id", item)]).await.map(|_| ())
}

pub(crate) async fn set_rating(provider: &SubsonicProvider, item: &str, rating: Option<u8>) -> Result<(), CoreError> {
    let stars = rating.unwrap_or(0).min(5).to_string();
    provider
        .api_json("setRating", &[("id", item), ("rating", stars.as_str())])
        .await
        .map(|_| ())
}
