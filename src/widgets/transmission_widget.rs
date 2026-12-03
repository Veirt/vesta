use std::cmp::Ordering;

use async_trait::async_trait;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{VestaError, VestaResult};
use crate::http_client::{join_url, parse_logged, read_bounded_body};
use crate::widget_system::{
    WidgetContext, WidgetField, WidgetHandler, WidgetQuery, default_refresh_30, password_field,
    refresh_interval_field, url_field, username_field,
};

const WIDGET_NAME: &str = "Transmission";
const SESSION_ID_HEADER: &str = "X-Transmission-Session-Id";
const RPC_SUFFIX: &str = "/transmission/rpc";

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(
        default = "default_refresh_30",
        deserialize_with = "crate::widget_system::debounced_u64"
    )]
    pub refresh_interval: u64,
}

#[derive(Deserialize, Debug)]
struct RpcEnvelope {
    #[serde(default)]
    result: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct SessionStatsArgs {
    #[serde(default)]
    download_speed: u64,
    #[serde(default)]
    upload_speed: u64,
    #[serde(default)]
    active_torrent_count: u64,
    #[serde(default)]
    torrent_count: u64,
}

#[derive(Deserialize, Debug, Default)]
struct TorrentGetArgs {
    #[serde(default)]
    torrents: Vec<RpcTorrent>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct RpcTorrent {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: i64,
    #[serde(default)]
    percent_done: f64,
    #[serde(default)]
    rate_download: u64,
    #[serde(default)]
    rate_upload: u64,
}

fn rpc_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    if trimmed.ends_with(RPC_SUFFIX) {
        trimmed.to_string()
    } else {
        join_url(base_url, RPC_SUFFIX)
    }
}

fn map_torrent_state(status: i64) -> &'static str {
    match status {
        0 => "paused",
        1 | 2 => "checking",
        3 | 5 => "queued",
        4 => "downloading",
        6 => "seeding",
        _ => "paused",
    }
}

fn state_priority(state: &str) -> u8 {
    match state {
        "downloading" => 0,
        "checking" | "queued" => 1,
        "seeding" => 2,
        _ => 3,
    }
}

fn sanitize_ratio(percent_done: f64) -> f64 {
    if percent_done.is_finite() {
        percent_done.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn progress_percent(percent_done: f64) -> f64 {
    (sanitize_ratio(percent_done) * 1000.0).round() / 10.0
}

fn compare_torrents(a: &RpcTorrent, b: &RpcTorrent) -> Ordering {
    let priority_a = state_priority(map_torrent_state(a.status));
    let priority_b = state_priority(map_torrent_state(b.status));
    priority_a
        .cmp(&priority_b)
        .then_with(|| match priority_a {
            0 => b.rate_download.cmp(&a.rate_download).then_with(|| {
                sanitize_ratio(b.percent_done).total_cmp(&sanitize_ratio(a.percent_done))
            }),
            2 => b.rate_upload.cmp(&a.rate_upload),
            _ => sanitize_ratio(b.percent_done).total_cmp(&sanitize_ratio(a.percent_done)),
        })
        .then_with(|| a.id.cmp(&b.id))
}

fn top_torrents(mut torrents: Vec<RpcTorrent>, limit: usize) -> Vec<Value> {
    torrents.sort_by(compare_torrents);
    torrents
        .into_iter()
        .take(limit)
        .map(|torrent| {
            let name = if torrent.name.trim().is_empty() {
                format!("Torrent #{}", torrent.id)
            } else {
                torrent.name
            };
            json!({
                "id": torrent.id,
                "name": name,
                "state": map_torrent_state(torrent.status),
                "progress_percent": progress_percent(torrent.percent_done),
                "download_speed": torrent.rate_download,
                "upload_speed": torrent.rate_upload,
            })
        })
        .collect()
}

fn tile_payload(stats: SessionStatsArgs, torrents: Vec<RpcTorrent>) -> Value {
    let mut downloading_count = 0u64;
    let mut seeding_count = 0u64;
    let mut paused_count = 0u64;
    for torrent in &torrents {
        match map_torrent_state(torrent.status) {
            "downloading" => downloading_count += 1,
            "seeding" => seeding_count += 1,
            "paused" => paused_count += 1,
            _ => {}
        }
    }
    let total_count = if stats.torrent_count > 0 {
        stats.torrent_count
    } else {
        torrents.len() as u64
    };

    json!({
        "download_speed": stats.download_speed,
        "upload_speed": stats.upload_speed,
        "active_count": stats.active_torrent_count,
        "downloading_count": downloading_count,
        "seeding_count": seeding_count,
        "paused_count": paused_count,
        "total_count": total_count,
        "torrents": top_torrents(torrents, 3),
    })
}

pub struct TransmissionWidget {
    client: reqwest::Client,
}

impl TransmissionWidget {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    fn build_rpc_request(
        &self,
        endpoint_url: &str,
        config: &Config,
        session_id: Option<&str>,
        body: &Value,
    ) -> reqwest::RequestBuilder {
        let mut request = self.client.post(endpoint_url).json(body);
        if !config.username.trim().is_empty() {
            request = request.basic_auth(&config.username, Some(&config.password));
        }
        if let Some(session_id) = session_id {
            request = request.header(SESSION_ID_HEADER, session_id);
        }
        request
    }

    async fn send_rpc_request(
        &self,
        endpoint_url: &str,
        config: &Config,
        session_id: Option<&str>,
        method: &str,
        body: &Value,
    ) -> VestaResult<reqwest::Response> {
        self.build_rpc_request(endpoint_url, config, session_id, body)
            .send()
            .await
            .map_err(|error| {
                tracing::warn!(
                    widget = WIDGET_NAME,
                    method,
                    %error,
                    "Transmission request failed"
                );
                VestaError::ApiError {
                    status: StatusCode::BAD_GATEWAY,
                    message: format!(
                        "Transmission {method} request failed: could not reach server"
                    ),
                }
            })
    }

    async fn rpc_call<T: serde::de::DeserializeOwned>(
        &self,
        endpoint_url: &str,
        config: &Config,
        session_id: &mut Option<String>,
        method: &str,
        body: &Value,
    ) -> VestaResult<T> {
        let mut response = self
            .send_rpc_request(endpoint_url, config, session_id.as_deref(), method, body)
            .await?;

        if response.status() == StatusCode::CONFLICT
            && let Some(new_session_id) = response
                .headers()
                .get(SESSION_ID_HEADER)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        {
            *session_id = Some(new_session_id);
            response = self
                .send_rpc_request(endpoint_url, config, session_id.as_deref(), method, body)
                .await?;
        }

        let status = response.status();
        if !status.is_success() {
            tracing::warn!(
                widget = WIDGET_NAME,
                method,
                %status,
                "Transmission returned error status"
            );
            return Err(VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: format!("Transmission {method} request failed: HTTP {status}"),
            });
        }

        let bytes = read_bounded_body(response, WIDGET_NAME, method).await?;
        let envelope: RpcEnvelope = serde_json::from_slice(&bytes).map_err(|error| {
            let payload: String = String::from_utf8_lossy(&bytes).chars().take(512).collect();
            tracing::warn!(
                widget = WIDGET_NAME,
                method,
                %error,
                payload,
                "Transmission payload did not match the expected shape"
            );
            VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: format!(
                    "Transmission {method} payload did not match the expected shape: {error}"
                ),
            }
        })?;

        if envelope.result != "success" {
            let result: String = envelope.result.chars().take(200).collect();
            tracing::warn!(
                widget = WIDGET_NAME,
                method,
                result,
                "Transmission RPC returned non-success result"
            );
            return Err(VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: format!("Transmission {method} RPC call failed"),
            });
        }

        let arguments = if envelope.arguments.is_null() {
            json!({})
        } else {
            envelope.arguments
        };
        parse_logged(WIDGET_NAME, method, &arguments)
    }
}

#[async_trait]
impl WidgetHandler for TransmissionWidget {
    fn name(&self) -> &str {
        WIDGET_NAME
    }

    fn description(&self) -> &str {
        "Shows Transmission transfer speeds, torrent counts, and active transfers."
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
                "Transmission URL",
                "The base URL of your Transmission daemon (e.g. http://host:9091).",
            ),
            username_field(false, "Optional RPC username if authentication is enabled."),
            password_field(
                false,
                "Optional RPC password. Stored in config.toml; protect that file as a secret.",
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
        let endpoint_url = rpc_endpoint(&config.url);
        let mut session_id: Option<String> = None;

        let stats: SessionStatsArgs = self
            .rpc_call(
                &endpoint_url,
                &config,
                &mut session_id,
                "session-stats",
                &json!({ "method": "session-stats" }),
            )
            .await?;

        let torrents: TorrentGetArgs = self
            .rpc_call(
                &endpoint_url,
                &config,
                &mut session_id,
                "torrent-get",
                &json!({
                    "method": "torrent-get",
                    "arguments": {
                        "fields": ["id", "name", "status", "percentDone", "rateDownload", "rateUpload"]
                    }
                }),
            )
            .await?;

        Ok(tile_payload(stats, torrents.torrents))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use axum::{
        Json, Router,
        extract::State,
        http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
        response::{IntoResponse, Response},
        routing::post,
    };
    use serde_json::{Value, json};

    use crate::error::VestaError;
    use crate::http_client::create_default_client;
    use crate::metrics::service::NodeService;
    use crate::widget_system::{WidgetContext, WidgetHandler, WidgetQuery};

    use super::{
        Config, RpcTorrent, SESSION_ID_HEADER, SessionStatsArgs, TransmissionWidget,
        map_torrent_state, progress_percent, rpc_endpoint, tile_payload, top_torrents,
    };

    #[test]
    fn endpoint_url_normalization() {
        assert_eq!(
            rpc_endpoint("http://host:9091"),
            "http://host:9091/transmission/rpc"
        );
        assert_eq!(
            rpc_endpoint("http://host:9091/"),
            "http://host:9091/transmission/rpc"
        );
        assert_eq!(
            rpc_endpoint("http://host:9091/transmission/rpc"),
            "http://host:9091/transmission/rpc"
        );
        assert_eq!(
            rpc_endpoint("http://host:9091/transmission/rpc/"),
            "http://host:9091/transmission/rpc"
        );
        assert_eq!(
            rpc_endpoint("http://host:9091/prefix/"),
            "http://host:9091/prefix/transmission/rpc"
        );
        assert_eq!(
            rpc_endpoint("http://host:9091/prefix/transmission/rpc"),
            "http://host:9091/prefix/transmission/rpc"
        );
    }

    #[test]
    fn maps_transmission_status_codes() {
        assert_eq!(map_torrent_state(0), "paused");
        assert_eq!(map_torrent_state(1), "checking");
        assert_eq!(map_torrent_state(2), "checking");
        assert_eq!(map_torrent_state(3), "queued");
        assert_eq!(map_torrent_state(4), "downloading");
        assert_eq!(map_torrent_state(5), "queued");
        assert_eq!(map_torrent_state(6), "seeding");
        assert_eq!(map_torrent_state(99), "paused");
        assert_eq!(map_torrent_state(-1), "paused");
    }

    #[test]
    fn progress_percent_clamps_and_rounds_to_tenths() {
        assert_eq!(progress_percent(0.724), 72.4);
        assert_eq!(progress_percent(0.7246), 72.5);
        assert_eq!(progress_percent(0.0), 0.0);
        assert_eq!(progress_percent(1.0), 100.0);
        assert_eq!(progress_percent(-0.25), 0.0);
        assert_eq!(progress_percent(1.5), 100.0);
        assert_eq!(progress_percent(f64::NAN), 0.0);
    }

    #[test]
    fn top_torrents_sorts_by_priority_and_caps_at_three() {
        let torrents = vec![
            RpcTorrent {
                id: 1,
                name: "Paused.iso".to_string(),
                status: 0,
                percent_done: 0.9,
                rate_download: 0,
                rate_upload: 0,
            },
            RpcTorrent {
                id: 2,
                name: "SeedSlow.iso".to_string(),
                status: 6,
                percent_done: 1.0,
                rate_download: 0,
                rate_upload: 100,
            },
            RpcTorrent {
                id: 3,
                name: "SeedFast.iso".to_string(),
                status: 6,
                percent_done: 1.0,
                rate_download: 0,
                rate_upload: 9_000,
            },
            RpcTorrent {
                id: 4,
                name: "Checking.iso".to_string(),
                status: 2,
                percent_done: 0.4,
                rate_download: 0,
                rate_upload: 0,
            },
            RpcTorrent {
                id: 5,
                name: "DownSameRateLowPct.iso".to_string(),
                status: 4,
                percent_done: 0.25,
                rate_download: 5_000,
                rate_upload: 0,
            },
            RpcTorrent {
                id: 6,
                name: "DownSameRateHighPct.iso".to_string(),
                status: 4,
                percent_done: 0.85,
                rate_download: 5_000,
                rate_upload: 0,
            },
            RpcTorrent {
                id: 7,
                name: "DownFastest.iso".to_string(),
                status: 4,
                percent_done: 0.1,
                rate_download: 12_000,
                rate_upload: 0,
            },
        ];

        let top = top_torrents(torrents, 3);
        let ids: Vec<i64> = top.iter().map(|t| t["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, vec![7, 6, 5]);

        let mixed = vec![
            RpcTorrent {
                id: 10,
                name: "Paused.iso".to_string(),
                status: 0,
                percent_done: 0.5,
                rate_download: 0,
                rate_upload: 0,
            },
            RpcTorrent {
                id: 11,
                name: "SeedLow.iso".to_string(),
                status: 6,
                percent_done: 1.0,
                rate_download: 0,
                rate_upload: 50,
            },
            RpcTorrent {
                id: 12,
                name: "SeedHigh.iso".to_string(),
                status: 6,
                percent_done: 1.0,
                rate_download: 0,
                rate_upload: 500,
            },
            RpcTorrent {
                id: 13,
                name: "Queued.iso".to_string(),
                status: 3,
                percent_done: 0.0,
                rate_download: 0,
                rate_upload: 0,
            },
        ];
        let mixed_top = top_torrents(mixed, 3);
        let mixed_ids: Vec<i64> = mixed_top
            .iter()
            .map(|t| t["id"].as_i64().unwrap())
            .collect();
        assert_eq!(mixed_ids, vec![13, 12, 11]);
    }

    #[test]
    fn tile_payload_falls_back_total_count_and_blank_name() {
        let payload = tile_payload(
            SessionStatsArgs::default(),
            vec![
                RpcTorrent {
                    id: 42,
                    name: "   ".to_string(),
                    status: 4,
                    percent_done: 0.5,
                    rate_download: 1024,
                    rate_upload: 0,
                },
                RpcTorrent {
                    id: 43,
                    name: "Debian.iso".to_string(),
                    status: 6,
                    percent_done: 1.0,
                    rate_download: 0,
                    rate_upload: 2048,
                },
            ],
        );
        assert_eq!(payload["total_count"], json!(2));
        assert_eq!(payload["downloading_count"], json!(1));
        assert_eq!(payload["seeding_count"], json!(1));
        assert_eq!(payload["paused_count"], json!(0));
        assert_eq!(payload["torrents"][0]["name"], json!("Torrent #42"));
    }

    #[derive(Clone)]
    struct MockState {
        expected_auth: Option<String>,
        session_id: String,
        requests: Arc<AtomicUsize>,
    }

    async fn mock_transmission_rpc(
        State(state): State<MockState>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        state.requests.fetch_add(1, Ordering::SeqCst);

        let auth_header = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        match (&state.expected_auth, auth_header) {
            (Some(expected), Some(actual)) if actual == expected => {}
            (None, None) => {}
            _ => return StatusCode::UNAUTHORIZED.into_response(),
        }

        let got_session = headers
            .get(SESSION_ID_HEADER)
            .and_then(|value| value.to_str().ok());
        if got_session != Some(state.session_id.as_str()) {
            let mut resp_headers = HeaderMap::new();
            resp_headers.insert(
                HeaderName::from_static("x-transmission-session-id"),
                HeaderValue::from_str(&state.session_id).unwrap(),
            );
            return (StatusCode::CONFLICT, resp_headers).into_response();
        }

        match body.get("method").and_then(Value::as_str) {
            Some("session-stats") => Json(json!({
                "result": "success",
                "arguments": {
                    "downloadSpeed": 14_820_000,
                    "uploadSpeed": 2_150_000,
                    "activeTorrentCount": 3,
                    "pausedTorrentCount": 1,
                    "torrentCount": 21
                }
            }))
            .into_response(),
            Some("torrent-get") => Json(json!({
                "result": "success",
                "arguments": {
                    "torrents": [
                        {
                            "id": 1,
                            "name": "Ubuntu 24.04.iso",
                            "status": 4,
                            "percentDone": 0.724,
                            "rateDownload": 10_240_000,
                            "rateUpload": 512_000
                        },
                        {
                            "id": 2,
                            "name": "Fedora 41.iso",
                            "status": 4,
                            "percentDone": 0.35,
                            "rateDownload": 4_580_000,
                            "rateUpload": 100_000
                        },
                        {
                            "id": 3,
                            "name": "Arch Linux.iso",
                            "status": 6,
                            "percentDone": 1.0,
                            "rateDownload": 0,
                            "rateUpload": 1_538_000
                        },
                        {
                            "id": 4,
                            "name": "Paused.iso",
                            "status": 0,
                            "percentDone": 0.12,
                            "rateDownload": 0,
                            "rateUpload": 0
                        }
                    ]
                }
            }))
            .into_response(),
            _ => Json(json!({ "result": "unknown method" })).into_response(),
        }
    }

    #[tokio::test]
    async fn handle_request_completes_409_handshake_with_basic_auth_and_reuses_session_id() {
        let requests = Arc::new(AtomicUsize::new(0));
        let state = MockState {
            // Base64("admin:secret") == "YWRtaW46c2VjcmV0"
            expected_auth: Some("Basic YWRtaW46c2VjcmV0".to_string()),
            session_id: "session-abc-123".to_string(),
            requests: requests.clone(),
        };
        let router = Router::new()
            .route("/transmission/rpc", post(mock_transmission_rpc))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = create_default_client().unwrap();
        let nodes = NodeService::start(&[], client.clone());
        let widget = TransmissionWidget::new(client);
        let payload = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "tx-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    username: "admin".to_string(),
                    password: "secret".to_string(),
                    refresh_interval: 30,
                },
            )
            .await
            .unwrap();
        nodes.shutdown();
        server.abort();

        // 1) session-stats -> 409, 2) session-stats retry -> 200, 3) torrent-get reusing session -> 200
        assert_eq!(requests.load(Ordering::SeqCst), 3);
        assert_eq!(payload["download_speed"], json!(14_820_000));
        assert_eq!(payload["upload_speed"], json!(2_150_000));
        assert_eq!(payload["active_count"], json!(3));
        assert_eq!(payload["downloading_count"], json!(2));
        assert_eq!(payload["seeding_count"], json!(1));
        assert_eq!(payload["paused_count"], json!(1));
        assert_eq!(payload["total_count"], json!(21));

        let torrents = payload["torrents"].as_array().unwrap();
        assert_eq!(torrents.len(), 3);
        assert_eq!(torrents[0]["id"], json!(1));
        assert_eq!(torrents[0]["name"], json!("Ubuntu 24.04.iso"));
        assert_eq!(torrents[0]["state"], json!("downloading"));
        assert_eq!(torrents[0]["progress_percent"], json!(72.4));
        assert_eq!(torrents[0]["download_speed"], json!(10_240_000));
        assert_eq!(torrents[0]["upload_speed"], json!(512_000));
        assert_eq!(torrents[1]["id"], json!(2));
        assert_eq!(torrents[2]["id"], json!(3));
    }

    #[tokio::test]
    async fn handle_request_omits_basic_auth_when_username_empty() {
        let requests = Arc::new(AtomicUsize::new(0));
        let state = MockState {
            expected_auth: None,
            session_id: "no-auth-session".to_string(),
            requests: requests.clone(),
        };
        let router = Router::new()
            .route("/transmission/rpc", post(mock_transmission_rpc))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = create_default_client().unwrap();
        let nodes = NodeService::start(&[], client.clone());
        let widget = TransmissionWidget::new(client);
        let payload = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "tx-2".to_string(),
                },
                Config {
                    url: format!("http://{address}/transmission/rpc"),
                    username: String::new(),
                    password: String::new(),
                    refresh_interval: 30,
                },
            )
            .await
            .unwrap();
        nodes.shutdown();
        server.abort();

        assert_eq!(requests.load(Ordering::SeqCst), 3);
        assert_eq!(payload["total_count"], json!(21));
    }

    #[tokio::test]
    async fn handle_request_maps_401_to_bad_gateway_without_leaking_url() {
        let router = Router::new().route(
            "/transmission/rpc",
            post(|| async { StatusCode::UNAUTHORIZED }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = create_default_client().unwrap();
        let nodes = NodeService::start(&[], client.clone());
        let widget = TransmissionWidget::new(client);
        let err = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "tx-3".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    username: "wrong".to_string(),
                    password: "creds".to_string(),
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
        assert!(!message.contains("wrong"), "{message}");
        assert!(!message.contains("creds"), "{message}");
    }

    #[tokio::test]
    async fn handle_request_maps_non_success_rpc_result_to_bad_gateway() {
        let router = Router::new().route(
            "/transmission/rpc",
            post(|| async { Json(json!({ "result": "session-stats disabled" })) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = create_default_client().unwrap();
        let nodes = NodeService::start(&[], client.clone());
        let widget = TransmissionWidget::new(client);
        let err = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "tx-4".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    username: String::new(),
                    password: String::new(),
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
        assert!(message.contains("RPC call failed"), "{message}");
        assert!(!message.contains(&address.to_string()), "{message}");
    }
}
