use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::VestaResult;
use crate::http_client::{get_with_jellyfin_token, send_checked_logged};
use crate::widget_system::{
    WidgetContext, WidgetField, WidgetHandler, WidgetQuery, api_key_field, default_refresh_30,
    refresh_interval_field, url_field,
};

const MAX_SESSIONS: usize = 3;

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub url: String,
    pub key: String,
    #[serde(
        default = "default_refresh_30",
        deserialize_with = "crate::widget_system::debounced_u64"
    )]
    pub refresh_interval: u64,
}

#[derive(Deserialize, Debug, Default)]
struct NowPlayingItem {
    #[serde(alias = "Name", default)]
    name: Option<String>,
    #[serde(alias = "SeriesName", default)]
    series_name: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
struct PlayState {
    #[serde(alias = "IsPaused", default)]
    is_paused: Option<bool>,
    #[serde(alias = "PlayMethod", default)]
    play_method: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
struct SessionEntry {
    #[serde(alias = "UserName", default)]
    user_name: Option<String>,
    #[serde(alias = "Client", default)]
    client: Option<String>,
    #[serde(alias = "NowPlayingItem", default)]
    now_playing_item: Option<NowPlayingItem>,
    #[serde(alias = "PlayState", default)]
    play_state: Option<PlayState>,
    #[serde(alias = "TranscodingInfo", default)]
    transcoding_info: Option<Value>,
}

#[derive(Deserialize, Debug, Default)]
struct ItemCounts {
    #[serde(alias = "MovieCount", default)]
    movie_count: u64,
    #[serde(alias = "SeriesCount", default)]
    series_count: u64,
    #[serde(alias = "EpisodeCount", default)]
    episode_count: u64,
}

#[derive(Serialize, Debug)]
struct ActiveSession {
    user: String,
    title: String,
    client: String,
    paused: bool,
    transcoding: bool,
}

pub struct JellyfinWidget {
    client: reqwest::Client,
}

impl JellyfinWidget {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

fn format_title(item: &NowPlayingItem) -> String {
    let name = item
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let series = item
        .series_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (series, name) {
        (Some(series), Some(name)) => format!("{series} · {name}"),
        (Some(series), None) => series.to_string(),
        (None, Some(name)) => name.to_string(),
        (None, None) => "Untitled".to_string(),
    }
}

fn tile_payload(sessions: Vec<SessionEntry>, counts: ItemCounts) -> Value {
    let mut active: Vec<ActiveSession> = sessions
        .into_iter()
        .filter_map(|entry| {
            let item = entry.now_playing_item?;
            let user = entry
                .user_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown")
                .to_string();
            let title = format_title(&item);
            let client = entry
                .client
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .to_string();
            let paused = entry
                .play_state
                .as_ref()
                .and_then(|state| state.is_paused)
                .unwrap_or(false);
            let transcoding = entry.transcoding_info.is_some()
                || entry
                    .play_state
                    .as_ref()
                    .and_then(|state| state.play_method.as_deref())
                    .is_some_and(|method| method.eq_ignore_ascii_case("Transcode"));
            Some(ActiveSession {
                user,
                title,
                client,
                paused,
                transcoding,
            })
        })
        .collect();

    active.sort_by(|a, b| {
        a.paused
            .cmp(&b.paused)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.user.cmp(&b.user))
            .then_with(|| a.client.cmp(&b.client))
    });

    let active_streams = active.len();
    let transcoding_streams = active.iter().filter(|session| session.transcoding).count();
    active.truncate(MAX_SESSIONS);

    json!({
        "active_streams": active_streams,
        "transcoding_streams": transcoding_streams,
        "movies": counts.movie_count,
        "series": counts.series_count,
        "episodes": counts.episode_count,
        "sessions": active,
    })
}

#[async_trait]
impl WidgetHandler for JellyfinWidget {
    fn name(&self) -> &str {
        "Jellyfin"
    }

    fn description(&self) -> &str {
        "Shows Jellyfin active streams and media library counts."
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
            url_field("Jellyfin URL", "The base URL of your Jellyfin server."),
            api_key_field(
                "Create one in the Jellyfin dashboard. Stored in config.toml; protect that file as a secret.",
            ),
            refresh_interval_field(30),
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
        let (sessions, counts) = tokio::join!(
            send_checked_logged::<Vec<SessionEntry>>(
                get_with_jellyfin_token(&self.client, &config.url, "/Sessions", &config.key),
                "Jellyfin",
                "/Sessions",
            ),
            send_checked_logged::<ItemCounts>(
                get_with_jellyfin_token(&self.client, &config.url, "/Items/Counts", &config.key),
                "Jellyfin",
                "/Items/Counts",
            ),
        );

        Ok(tile_payload(sessions?, counts?))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, StatusCode};
    use axum::{Json, Router, routing::get};
    use serde_json::{Value, json};

    use crate::error::VestaError;
    use crate::widget_system::{WidgetContext, WidgetHandler, WidgetQuery};

    use super::{Config, ItemCounts, JellyfinWidget, SessionEntry, tile_payload};

    #[test]
    fn parses_pascal_case_sessions_and_item_counts() {
        let sessions: Vec<SessionEntry> = serde_json::from_value(json!([
            {
                "UserName": "idle-user",
                "Client": "Jellyfin Web",
                "NowPlayingItem": null
            },
            {
                "UserName": "idle-no-item",
                "Client": "Android TV"
            },
            {
                "UserName": "alex",
                "Client": "Jellyfin Web",
                "NowPlayingItem": {
                    "Name": "S02E01",
                    "SeriesName": "Severance"
                },
                "PlayState": {
                    "IsPaused": false,
                    "PlayMethod": "DirectPlay"
                },
                "TranscodingInfo": null
            },
            {
                "UserName": "sam",
                "Client": "Swiftfin",
                "NowPlayingItem": {
                    "Name": "Dune"
                },
                "PlayState": {
                    "IsPaused": true,
                    "PlayMethod": "DirectStream"
                }
            },
            {
                "UserName": "",
                "Client": "Infuse",
                "NowPlayingItem": {
                    "Name": "Arrival"
                },
                "PlayState": {
                    "IsPaused": false,
                    "PlayMethod": "DirectPlay"
                },
                "TranscodingInfo": {
                    "VideoCodec": "h264"
                }
            },
            {
                "UserName": "kai",
                "Client": "Jellyfin Media Player",
                "NowPlayingItem": {
                    "Name": "E01",
                    "SeriesName": "Andor"
                },
                "PlayState": {
                    "IsPaused": false,
                    "PlayMethod": "Transcode"
                }
            }
        ]))
        .expect("PascalCase Jellyfin sessions should parse");

        let counts: ItemCounts = serde_json::from_value(json!({
            "MovieCount": 412,
            "SeriesCount": 86,
            "EpisodeCount": 3240
        }))
        .expect("PascalCase item counts should parse");

        let payload = tile_payload(sessions, counts);
        assert_eq!(payload["active_streams"], json!(4));
        assert_eq!(payload["transcoding_streams"], json!(2));
        assert_eq!(payload["movies"], json!(412));
        assert_eq!(payload["series"], json!(86));
        assert_eq!(payload["episodes"], json!(3240));
        assert_eq!(
            payload["sessions"],
            json!([
                {
                    "user": "kai",
                    "title": "Andor · E01",
                    "client": "Jellyfin Media Player",
                    "paused": false,
                    "transcoding": true
                },
                {
                    "user": "Unknown",
                    "title": "Arrival",
                    "client": "Infuse",
                    "paused": false,
                    "transcoding": true
                },
                {
                    "user": "alex",
                    "title": "Severance · S02E01",
                    "client": "Jellyfin Web",
                    "paused": false,
                    "transcoding": false
                }
            ])
        );
    }

    #[test]
    fn handles_missing_optional_fields_and_sorts_playing_before_paused() {
        let sessions: Vec<SessionEntry> = serde_json::from_value(json!([
            {
                "UserName": "paused-user",
                "NowPlayingItem": {
                    "Name": "Alpha"
                },
                "PlayState": {
                    "IsPaused": true
                }
            },
            {
                "NowPlayingItem": {}
            }
        ]))
        .unwrap();
        let counts: ItemCounts = serde_json::from_value(json!({})).unwrap();

        let payload = tile_payload(sessions, counts);
        assert_eq!(payload["active_streams"], json!(2));
        assert_eq!(payload["transcoding_streams"], json!(0));
        assert_eq!(payload["movies"], json!(0));
        assert_eq!(payload["series"], json!(0));
        assert_eq!(payload["episodes"], json!(0));
        assert_eq!(
            payload["sessions"],
            json!([
                {
                    "user": "Unknown",
                    "title": "Untitled",
                    "client": "",
                    "paused": false,
                    "transcoding": false
                },
                {
                    "user": "paused-user",
                    "title": "Alpha",
                    "client": "",
                    "paused": true,
                    "transcoding": false
                }
            ])
        );
    }

    #[tokio::test]
    async fn handle_request_sends_emby_token_and_maps_401_to_bad_gateway() {
        const TOKEN: &str = "secret-jellyfin-token";

        async fn sessions_handler(headers: HeaderMap) -> (StatusCode, Json<Value>) {
            if headers
                .get("x-emby-token")
                .and_then(|value| value.to_str().ok())
                != Some(TOKEN)
            {
                return (StatusCode::UNAUTHORIZED, Json(json!({})));
            }
            (
                StatusCode::OK,
                Json(json!([
                    {
                        "UserName": "alex",
                        "Client": "Jellyfin Web",
                        "NowPlayingItem": {
                            "Name": "S02E01",
                            "SeriesName": "Severance"
                        },
                        "PlayState": {
                            "IsPaused": false,
                            "PlayMethod": "DirectPlay"
                        }
                    }
                ])),
            )
        }

        async fn counts_handler(headers: HeaderMap) -> (StatusCode, Json<Value>) {
            if headers
                .get("x-emby-token")
                .and_then(|value| value.to_str().ok())
                != Some(TOKEN)
            {
                return (StatusCode::UNAUTHORIZED, Json(json!({})));
            }
            (
                StatusCode::OK,
                Json(json!({
                    "MovieCount": 120,
                    "SeriesCount": 34,
                    "EpisodeCount": 980
                })),
            )
        }

        let router = Router::new()
            .route("/Sessions", get(sessions_handler))
            .route("/Items/Counts", get(counts_handler));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let nodes = crate::metrics::service::NodeService::start(
            &[],
            crate::http_client::create_default_client().unwrap(),
        );
        let ctx = WidgetContext {
            nodes: nodes.clone(),
        };
        let widget = JellyfinWidget::new(reqwest::Client::new());

        let payload = widget
            .handle_request(
                ctx.clone(),
                WidgetQuery {
                    id: "jellyfin-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    key: TOKEN.to_string(),
                    refresh_interval: 30,
                },
            )
            .await
            .expect("valid X-Emby-Token should succeed");

        assert_eq!(payload["active_streams"], json!(1));
        assert_eq!(payload["transcoding_streams"], json!(0));
        assert_eq!(payload["movies"], json!(120));
        assert_eq!(payload["series"], json!(34));
        assert_eq!(payload["episodes"], json!(980));
        assert_eq!(payload["sessions"][0]["title"], json!("Severance · S02E01"));

        let bad_token = "wrong-secret-token";
        let err = widget
            .handle_request(
                ctx,
                WidgetQuery {
                    id: "jellyfin-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    key: bad_token.to_string(),
                    refresh_interval: 30,
                },
            )
            .await
            .unwrap_err();

        nodes.shutdown();
        server.abort();

        let VestaError::ApiError { status, message } = err else {
            panic!("expected ApiError");
        };
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(message.contains("HTTP 401"), "{message}");
        assert!(!message.contains(&address.to_string()), "{message}");
        assert!(!message.contains(bad_token), "{message}");
    }
}
