use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::VestaResult;
use crate::http_client::{get_with_api_key, send_checked_logged};
use crate::widget_system::{
    WidgetContext, WidgetField, WidgetHandler, WidgetQuery, api_key_field, default_refresh_60,
    refresh_interval_field, url_field,
};

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub url: String,
    pub key: String,
    #[serde(
        default = "default_refresh_60",
        deserialize_with = "crate::widget_system::debounced_u64"
    )]
    pub refresh_interval: u64,
}

#[derive(Debug, Default, Deserialize)]
struct RequestCount {
    #[serde(default)]
    pending: u64,
    #[serde(default)]
    approved: u64,
    #[serde(default)]
    processing: u64,
    #[serde(default)]
    available: u64,
    #[serde(default)]
    total: u64,
}

#[derive(Debug, Default, Deserialize)]
struct RequestList {
    #[serde(default)]
    results: Vec<RequestEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestEntry {
    id: u64,
    #[serde(default)]
    status: u8,
    #[serde(rename = "type", default)]
    media_type: String,
    #[serde(default)]
    media: Option<MediaRef>,
    #[serde(default)]
    requested_by: Option<RequestedBy>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MediaRef {
    #[serde(default)]
    tmdb_id: Option<u64>,
    #[serde(default)]
    status: Option<u8>,
    #[serde(default)]
    media_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestedBy {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    jellyfin_username: Option<String>,
    #[serde(default)]
    plex_username: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct MediaDetails {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct RecentRequest {
    id: u64,
    title: String,
    media_type: &'static str,
    status: &'static str,
    requested_by: String,
}

pub struct SeerrWidget {
    client: reqwest::Client,
}

impl SeerrWidget {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    async fn resolve_title(
        &self,
        config: &Config,
        request_id: u64,
        media_type: &str,
        tmdb_id: Option<u64>,
    ) -> String {
        let fallback = fallback_title(request_id, media_type, tmdb_id);
        let Some(id) = tmdb_id else {
            return fallback;
        };
        let path = if media_type == "tv" {
            format!("/api/v1/tv/{id}")
        } else {
            format!("/api/v1/movie/{id}")
        };
        let Ok(details) = send_checked_logged::<MediaDetails>(
            get_with_api_key(&self.client, &config.url, &path, &config.key),
            "Seerr",
            &path,
        )
        .await
        else {
            return fallback;
        };

        let candidates = if media_type == "tv" {
            [details.name.as_deref(), details.title.as_deref()]
        } else {
            [details.title.as_deref(), details.name.as_deref()]
        };
        candidates
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|title| !title.is_empty())
            .map(str::to_string)
            .unwrap_or(fallback)
    }

    async fn resolve_entry(
        &self,
        config: &Config,
        entry: Option<RequestEntry>,
    ) -> Option<RecentRequest> {
        let entry = entry?;
        let media_type = normalize_media_type(
            &entry.media_type,
            entry.media.as_ref().and_then(|m| m.media_type.as_deref()),
        );
        let tmdb_id = entry.media.as_ref().and_then(|m| m.tmdb_id);
        let media_status = entry.media.as_ref().and_then(|m| m.status);
        let title = self
            .resolve_title(config, entry.id, media_type, tmdb_id)
            .await;

        Some(RecentRequest {
            id: entry.id,
            title,
            media_type,
            status: effective_status(entry.status, media_status),
            requested_by: requester_name(entry.requested_by.as_ref()),
        })
    }
}

fn normalize_media_type(request_type: &str, media_type: Option<&str>) -> &'static str {
    let raw = match request_type.trim() {
        "" => media_type.map(str::trim).unwrap_or_default(),
        other => other,
    };
    if raw.eq_ignore_ascii_case("tv") {
        "tv"
    } else {
        "movie"
    }
}

fn effective_status(request_status: u8, media_status: Option<u8>) -> &'static str {
    match request_status {
        3 => "declined",
        4 => "failed",
        1 => "pending",
        _ if media_status == Some(5) || request_status == 5 => "available",
        _ if matches!(media_status, Some(3 | 4)) => "processing",
        _ => "approved",
    }
}

fn requester_name(requested_by: Option<&RequestedBy>) -> String {
    let Some(user) = requested_by else {
        return String::new();
    };
    [
        user.display_name.as_deref(),
        user.jellyfin_username.as_deref(),
        user.plex_username.as_deref(),
        user.username.as_deref(),
        user.email.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|name| !name.is_empty())
    .unwrap_or_default()
    .to_string()
}

fn fallback_title(request_id: u64, media_type: &str, tmdb_id: Option<u64>) -> String {
    match tmdb_id {
        Some(id) if media_type == "tv" => format!("TV #{id}"),
        Some(id) => format!("Movie #{id}"),
        None => format!("Request #{request_id}"),
    }
}

#[async_trait]
impl WidgetHandler for SeerrWidget {
    fn name(&self) -> &str {
        "Seerr"
    }

    fn description(&self) -> &str {
        "Shows Seerr, Jellyseerr, or Overseerr request counts and recent requests."
    }

    fn default_size(&self) -> (u8, u8) {
        (4, 2)
    }

    fn min_size(&self) -> (u8, u8) {
        (3, 2)
    }

    type Config = Config;

    fn fields(&self) -> Vec<WidgetField> {
        vec![
            url_field(
                "Seerr URL",
                "The base URL of your Seerr, Jellyseerr, or Overseerr instance.",
            ),
            api_key_field("Stored in config.toml; protect that file as a secret."),
            refresh_interval_field(60),
        ]
    }

    fn refresh_interval_secs(&self, config: &Config) -> Option<u64> {
        Some(config.refresh_interval)
    }

    async fn handle_request(
        &self,
        _ctx: WidgetContext,
        _query: WidgetQuery,
        config: Config,
    ) -> VestaResult<Value> {
        let (counts, requests) = tokio::join!(
            send_checked_logged::<RequestCount>(
                get_with_api_key(
                    &self.client,
                    &config.url,
                    "/api/v1/request/count",
                    &config.key
                ),
                "Seerr",
                "/api/v1/request/count",
            ),
            send_checked_logged::<RequestList>(
                get_with_api_key(&self.client, &config.url, "/api/v1/request", &config.key)
                    .query(&[("take", "5"), ("skip", "0"), ("sort", "added")]),
                "Seerr",
                "/api/v1/request",
            ),
        );
        let counts = counts?;
        let requests = requests?;

        let mut top = requests.results.into_iter().take(3);
        let (first, second, third) = tokio::join!(
            self.resolve_entry(&config, top.next()),
            self.resolve_entry(&config, top.next()),
            self.resolve_entry(&config, top.next()),
        );
        let recent: Vec<RecentRequest> = [first, second, third].into_iter().flatten().collect();

        Ok(json!({
            "pending": counts.pending,
            "approved": counts.approved,
            "processing": counts.processing,
            "available": counts.available,
            "total": counts.total,
            "recent": recent,
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use axum::{
        Json, Router,
        extract::{Path, Query},
        http::{HeaderMap, StatusCode},
        routing::get,
    };
    use serde_json::{Value, json};

    use crate::error::VestaError;
    use crate::http_client::create_default_client;
    use crate::metrics::service::NodeService;
    use crate::widget_system::{WidgetContext, WidgetHandler, WidgetQuery};

    use super::{
        Config, RequestCount, RequestEntry, RequestList, RequestedBy, SeerrWidget,
        effective_status, fallback_title, normalize_media_type, requester_name,
    };

    #[test]
    fn status_mapping_covers_all_states() {
        assert_eq!(effective_status(1, None), "pending");
        assert_eq!(effective_status(1, Some(5)), "pending");
        assert_eq!(effective_status(3, None), "declined");
        assert_eq!(effective_status(3, Some(5)), "declined");
        assert_eq!(effective_status(4, None), "failed");
        assert_eq!(effective_status(4, Some(3)), "failed");
        assert_eq!(effective_status(2, Some(5)), "available");
        assert_eq!(effective_status(5, None), "available");
        assert_eq!(effective_status(5, Some(3)), "available");
        assert_eq!(effective_status(2, Some(3)), "processing");
        assert_eq!(effective_status(2, Some(4)), "processing");
        assert_eq!(effective_status(2, Some(2)), "approved");
        assert_eq!(effective_status(2, None), "approved");
    }

    #[test]
    fn requester_name_follows_fallback_chain() {
        assert_eq!(requester_name(None), "");
        assert_eq!(
            requester_name(Some(&RequestedBy {
                display_name: Some("Alex".to_string()),
                jellyfin_username: Some("alex_jf".to_string()),
                plex_username: Some("alex_plex".to_string()),
                username: Some("alex_user".to_string()),
                email: Some("alex@example.com".to_string()),
            })),
            "Alex"
        );
        assert_eq!(
            requester_name(Some(&RequestedBy {
                display_name: Some("   ".to_string()),
                jellyfin_username: Some("alex_jf".to_string()),
                plex_username: Some("alex_plex".to_string()),
                username: None,
                email: None,
            })),
            "alex_jf"
        );
        assert_eq!(
            requester_name(Some(&RequestedBy {
                plex_username: Some("alex_plex".to_string()),
                username: Some("alex_user".to_string()),
                email: Some("alex@example.com".to_string()),
                ..Default::default()
            })),
            "alex_plex"
        );
        assert_eq!(
            requester_name(Some(&RequestedBy {
                username: Some("alex_user".to_string()),
                email: Some("alex@example.com".to_string()),
                ..Default::default()
            })),
            "alex_user"
        );
        assert_eq!(
            requester_name(Some(&RequestedBy {
                email: Some("alex@example.com".to_string()),
                ..Default::default()
            })),
            "alex@example.com"
        );
    }

    #[test]
    fn missing_fields_fail_soft() {
        let counts: RequestCount = serde_json::from_value(json!({})).unwrap();
        assert_eq!(
            (
                counts.pending,
                counts.approved,
                counts.processing,
                counts.available,
                counts.total
            ),
            (0, 0, 0, 0, 0)
        );

        let list: RequestList = serde_json::from_value(json!({})).unwrap();
        assert!(list.results.is_empty());

        let entry: RequestEntry = serde_json::from_value(json!({ "id": 7 })).unwrap();
        assert_eq!(entry.id, 7);
        assert_eq!(entry.status, 0);
        assert_eq!(normalize_media_type(&entry.media_type, None), "movie");
        assert_eq!(normalize_media_type("", Some("tv")), "tv");
        assert_eq!(fallback_title(7, "movie", None), "Request #7");
        assert_eq!(fallback_title(7, "movie", Some(99)), "Movie #99");
        assert_eq!(fallback_title(7, "tv", Some(42)), "TV #42");
    }

    fn check_api_key(headers: &HeaderMap) -> Result<(), StatusCode> {
        match headers
            .get("X-Api-Key")
            .and_then(|value| value.to_str().ok())
        {
            Some("secret-key") => Ok(()),
            _ => Err(StatusCode::FORBIDDEN),
        }
    }

    async fn mock_count(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check_api_key(&headers)?;
        Ok(Json(json!({
            "pending": 3,
            "approved": 12,
            "processing": 2,
            "available": 148,
            "total": 165
        })))
    }

    async fn mock_requests(
        headers: HeaderMap,
        Query(params): Query<HashMap<String, String>>,
    ) -> Result<Json<Value>, StatusCode> {
        check_api_key(&headers)?;
        if params.get("take").map(String::as_str) != Some("5")
            || params.get("skip").map(String::as_str) != Some("0")
            || params.get("sort").map(String::as_str) != Some("added")
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(Json(json!({
            "results": [
                {
                    "id": 42,
                    "status": 1,
                    "type": "movie",
                    "media": { "tmdbId": 693134, "status": 2 },
                    "requestedBy": { "displayName": "alex" }
                },
                {
                    "id": 43,
                    "status": 2,
                    "type": "tv",
                    "media": { "tmdbId": 1396, "status": 3 },
                    "requestedBy": { "jellyfinUsername": "sam" }
                },
                {
                    "id": 44,
                    "status": 2,
                    "type": "movie",
                    "media": { "status": 5 },
                    "requestedBy": { "email": "pat@example.com" }
                },
                {
                    "id": 45,
                    "status": 3,
                    "type": "movie",
                    "media": { "tmdbId": 550, "status": 1 },
                    "requestedBy": { "username": "ignored" }
                }
            ]
        })))
    }

    async fn mock_movie(
        headers: HeaderMap,
        Path(id): Path<u64>,
    ) -> Result<Json<Value>, StatusCode> {
        check_api_key(&headers)?;
        if id == 693134 {
            Ok(Json(json!({ "title": "Dune: Part Two" })))
        } else {
            Err(StatusCode::NOT_FOUND)
        }
    }

    async fn mock_tv(headers: HeaderMap, Path(_id): Path<u64>) -> Result<Json<Value>, StatusCode> {
        check_api_key(&headers)?;
        Err(StatusCode::INTERNAL_SERVER_ERROR)
    }

    #[tokio::test]
    async fn handle_request_resolves_titles_fails_soft_and_maps_upstream_403() {
        let router = Router::new()
            .route("/api/v1/request/count", get(mock_count))
            .route("/api/v1/request", get(mock_requests))
            .route("/api/v1/movie/{id}", get(mock_movie))
            .route("/api/v1/tv/{id}", get(mock_tv));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = create_default_client().unwrap();
        let nodes = NodeService::start(&[], client.clone());
        let ctx = WidgetContext {
            nodes: nodes.clone(),
        };
        let widget = SeerrWidget::new(client);

        let payload = widget
            .handle_request(
                ctx.clone(),
                WidgetQuery {
                    id: "seerr-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    key: "secret-key".to_string(),
                    refresh_interval: 60,
                },
            )
            .await
            .unwrap();

        assert_eq!(payload["pending"], json!(3));
        assert_eq!(payload["approved"], json!(12));
        assert_eq!(payload["processing"], json!(2));
        assert_eq!(payload["available"], json!(148));
        assert_eq!(payload["total"], json!(165));
        assert_eq!(
            payload["recent"],
            json!([
                {
                    "id": 42,
                    "title": "Dune: Part Two",
                    "media_type": "movie",
                    "status": "pending",
                    "requested_by": "alex"
                },
                {
                    "id": 43,
                    "title": "TV #1396",
                    "media_type": "tv",
                    "status": "processing",
                    "requested_by": "sam"
                },
                {
                    "id": 44,
                    "title": "Request #44",
                    "media_type": "movie",
                    "status": "available",
                    "requested_by": "pat@example.com"
                }
            ])
        );

        let forbidden = widget
            .handle_request(
                ctx,
                WidgetQuery {
                    id: "seerr-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    key: "wrong-key".to_string(),
                    refresh_interval: 60,
                },
            )
            .await
            .unwrap_err();

        nodes.shutdown();
        server.abort();

        let VestaError::ApiError { status, message } = forbidden else {
            panic!("expected ApiError for upstream 403");
        };
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(message.contains("HTTP 403"), "{message}");
    }
}
