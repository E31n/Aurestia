//! Addresses, headers and the JSON requests every part of the provider sends.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::platform::{Secret, Service};
use au_net::http::{Request, Response};
use serde::de::DeserializeOwned;
use url::Url;

use crate::JellyfinProvider;
use crate::auth::AuthInfo;
use crate::dto::{ItemDto, ItemsResult};
use crate::invalid;

pub(crate) const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn attach(mut error: CoreError, id: SourceId) -> CoreError {
    if error.source.is_none() {
        error = error.from_source(id);
    }
    error
}

pub(crate) fn endpoint(base: &Url, id: SourceId, segments: &[&str]) -> Result<Url, CoreError> {
    let mut url = base.clone();
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| invalid(id, "the Jellyfin address cannot take a path"))?;
        path.pop_if_empty();
        for segment in segments {
            path.push(segment);
        }
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

pub(crate) struct ItemQuery<'a> {
    pub(crate) view: Option<&'a str>,
    pub(crate) start: u32,
    pub(crate) limit: u32,
    pub(crate) min_date_last_saved: Option<&'a str>,
    pub(crate) search: Option<&'a str>,
    pub(crate) detailed: bool,
}

impl JellyfinProvider {
    pub(crate) fn url_for(&self, segments: &[&str]) -> Result<Url, CoreError> {
        endpoint(&self.config.base, self.id, segments)
    }

    pub(crate) fn auth_header(&self, token: Option<&Secret>) -> String {
        self.config.authorization(token)
    }

    pub(crate) async fn get_response(&self, mut request: Request) -> Result<Response, CoreError> {
        if request.max_bytes.is_none() {
            request.max_bytes = Some(MAX_JSON_BYTES);
        }
        self.net.send(request).await.map_err(|error| attach(error, self.id))
    }

    pub(crate) async fn get_json<T: DeserializeOwned>(&self, url: Url, token: Option<&Secret>) -> Result<T, CoreError> {
        let mut request = Request::get(url, Service::Source(self.id));
        if let Some(token) = token {
            request.headers.insert("authorization", self.auth_header(Some(token)));
        }
        let response = self.get_response(request).await?;
        response.json().map_err(|error| attach(error, self.id))
    }

    pub(crate) fn items_url(&self, user_id: &str, query: &ItemQuery<'_>) -> Result<Url, CoreError> {
        let mut url = self.url_for(&["Items"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("userId", user_id);
            if let Some(view) = query.view {
                pairs.append_pair("parentId", view);
            }
            pairs.append_pair("recursive", "true");
            pairs.append_pair("includeItemTypes", "Audio");
            pairs.append_pair("startIndex", &query.start.to_string());
            pairs.append_pair("limit", &query.limit.to_string());
            pairs.append_pair("sortBy", "SortName");
            if let Some(min_date) = query.min_date_last_saved {
                pairs.append_pair("minDateLastSaved", min_date);
            }
            if let Some(term) = query.search {
                pairs.append_pair("searchTerm", term);
            }
            if query.detailed {
                pairs.append_pair("enableUserData", "true");
                pairs.append_pair("fields", "MediaSources,Path,ProviderIds,Genres");
            } else {
                pairs.append_pair("enableUserData", "false");
                pairs.append_pair("enableImages", "false");
            }
        }
        Ok(url)
    }

    pub(crate) async fn items_page(&self, auth: &AuthInfo, query: &ItemQuery<'_>) -> Result<ItemsResult, CoreError> {
        let url = self.items_url(&auth.user_id, query)?;
        self.get_json(url, Some(&auth.token)).await
    }

    pub(crate) async fn music_views(&self, auth: &AuthInfo) -> Result<Vec<ItemDto>, CoreError> {
        let mut url = self.url_for(&["UserViews"])?;
        url.query_pairs_mut().append_pair("userId", &auth.user_id);
        let result: ItemsResult = self.get_json(url, Some(&auth.token)).await?;
        let mut views = Vec::new();
        for view in result.items {
            let is_music = view
                .collection_type
                .as_deref()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("music"));
            let has_id = view.id.as_deref().is_some_and(|id| !id.trim().is_empty());
            if is_music && has_id {
                views.push(view);
            }
        }
        Ok(views)
    }
}
