//! Addresses, headers and the JSON requests every part of the provider sends.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::{Secret, Service};
use au_net::http::{Body, Method, Request, Response};
use serde::Serialize;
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

/// Which saved-date filter an `/Items` request carries; combining both is an AND on the server, not an OR.
#[derive(Clone, Copy)]
pub(crate) enum MinDate<'a> {
    LastSaved(&'a str),
    LastSavedForUser(&'a str),
}

pub(crate) struct ItemQuery<'a> {
    pub(crate) view: Option<&'a str>,
    pub(crate) start: u32,
    pub(crate) limit: u32,
    pub(crate) min_date: Option<MinDate<'a>>,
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

    pub(crate) async fn send_no_body(&self, method: Method, url: Url, token: &Secret) -> Result<(), CoreError> {
        let mut request = Request::new(method, url, Service::Source(self.id));
        request.headers.insert("authorization", self.auth_header(Some(token)));
        let _ = self.get_response(request).await?;
        Ok(())
    }

    pub(crate) async fn post_json<B: Serialize>(
        &self,
        url: Url,
        token: &Secret,
        body: &B,
    ) -> Result<Response, CoreError> {
        let bytes = serde_json::to_vec(body).map_err(|_| {
            CoreError::new(ErrorCode::Internal, "could not encode the Jellyfin request").from_source(self.id)
        })?;
        let mut request = Request::new(Method::Post, url, Service::Source(self.id));
        request.headers.insert("content-type", "application/json");
        request.headers.insert("authorization", self.auth_header(Some(token)));
        request.body = Body::bytes(bytes);
        self.get_response(request).await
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
            if let Some(min_date) = &query.min_date {
                match min_date {
                    MinDate::LastSaved(value) => pairs.append_pair("minDateLastSaved", value),
                    MinDate::LastSavedForUser(value) => pairs.append_pair("minDateLastSavedForUser", value),
                };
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
        let mut views = self.all_music_views(auth).await?;
        if let Some(ids) = &self.config.libraries {
            views.retain(|view| view.id.as_ref().is_some_and(|id| ids.contains(id)));
            if views.len() != ids.len() {
                return Err(invalid(self.id, "a selected music library is unavailable"));
            }
        }
        Ok(views)
    }

    pub(crate) async fn all_music_views(&self, auth: &AuthInfo) -> Result<Vec<ItemDto>, CoreError> {
        let mut url = self.url_for(&["UserViews"])?;
        url.query_pairs_mut().append_pair("userId", &auth.user_id);
        let result: ItemsResult = self.get_json(url, Some(&auth.token)).await?;
        let mut views = Vec::new();
        for view in result.items {
            let is_music = view
                .collection_type
                .as_deref()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("music"));
            if is_music
                && view.id.as_deref().is_some_and(au_contracts::provider::valid_library_id)
                && !views.iter().any(|other: &ItemDto| other.id == view.id)
            {
                views.push(view);
            }
        }
        Ok(views)
    }
}
