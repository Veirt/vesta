use async_trait::async_trait;
use axum::http::StatusCode;
use reqwest::header::{CONTENT_TYPE, COOKIE, HeaderMap, REFERER, SET_COOKIE};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{VestaError, VestaResult};
use crate::http_client::{join_url, read_bounded_body, send_checked_logged, send_checked_with};
use crate::widget_system::{
    WidgetContext, WidgetField, WidgetHandler, WidgetQuery, default_refresh_30, password_field,
    refresh_interval_field, url_field, username_field,
};

const WIDGET_NAME: &str = "qBittorrent";
const LOGIN_ENDPOINT: &str = "/api/v2/auth/login";
const TRANSFER_INFO_ENDPOINT: &str = "/api/v2/transfer/info";
const TORRENTS_INFO_ENDPOINT: &str = "/api/v2/torrents/info";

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

#[derive(Deserialize, Debug, Default)]
struct TransferInfo {
    #[serde(default)]
    dl_info_speed: u64,
    #[serde(default)]
    up_info_speed: u64,
    #[serde(default)]
    connection_status: String,
}

#[derive(Deserialize, Debug, Default, Clone)]
struct TorrentEntry {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    dlspeed: u64,
    #[serde(default)]
    upspeed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TorrentState {
    Downloading,
    Seeding,
    Checking,
    Error,
    Paused,
}

impl TorrentState {
    fn from_raw(raw: &str) -> Self {
        match raw {
            "downloading" | "metaDL" | "forcedDL" | "queuedDL" | "stalledDL" | "allocating" => {
                Self::Downloading
            }
            "uploading" | "forcedUP" | "queuedUP" | "stalledUP" => Self::Seeding,
            "checkingDL" | "checkingUP" | "checkingResumeData" | "moving" => Self::Checking,
            "error" | "missingFiles" => Self::Error,
            _ => Self::Paused,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Seeding => "seeding",
            Self::Checking => "checking",
            Self::Error => "error",
            Self::Paused => "paused",
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            Self::Downloading => 0,
            Self::Error => 1,
            Self::Checking => 2,
            Self::Seeding => 3,
            Self::Paused => 4,
        }
    }
}

fn encode_login_form(username: &str, password: &str) -> String {
    let mut url = reqwest::Url::parse("http://localhost").expect("static localhost URL is valid");
    url.query_pairs_mut()
        .append_pair("username", username)
        .append_pair("password", password);
    url.query().unwrap_or_default().to_string()
}

fn extract_sid_cookie(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(SET_COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        let pair = raw.split(';').next().unwrap_or("").trim();
        if let Some(sid_value) = pair.strip_prefix("SID=") {
            let sid_value = sid_value.trim();
            if !sid_value.is_empty() {
                return Some(format!("SID={sid_value}"));
            }
        }
    }
    None
}

fn clamped_progress(progress: f64) -> f64 {
    if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn progress_percent(progress: f64) -> f64 {
    (clamped_progress(progress) * 1000.0).round() / 10.0
}

fn tile_payload(transfer: TransferInfo, torrents: Vec<TorrentEntry>) -> Value {
    let total_count = torrents.len();
    let mut downloading_count = 0usize;
    let mut seeding_count = 0usize;
    let mut paused_count = 0usize;

    let mut ranked = Vec::with_capacity(torrents.len());
    for torrent in torrents {
        let state = TorrentState::from_raw(&torrent.state);
        match state {
            TorrentState::Downloading => downloading_count += 1,
            TorrentState::Seeding => seeding_count += 1,
            TorrentState::Paused => paused_count += 1,
            TorrentState::Checking | TorrentState::Error => {}
        }

        if torrent.hash.trim().is_empty() || torrent.name.trim().is_empty() {
            continue;
        }
        ranked.push((state, torrent));
    }

    ranked.sort_by(|(state_a, a), (state_b, b)| {
        state_a
            .sort_rank()
            .cmp(&state_b.sort_rank())
            .then_with(|| match state_a {
                TorrentState::Downloading => b.dlspeed.cmp(&a.dlspeed).then_with(|| {
                    clamped_progress(b.progress).total_cmp(&clamped_progress(a.progress))
                }),
                TorrentState::Seeding => b.upspeed.cmp(&a.upspeed),
                TorrentState::Error | TorrentState::Checking | TorrentState::Paused => b
                    .dlspeed
                    .cmp(&a.dlspeed)
                    .then_with(|| b.upspeed.cmp(&a.upspeed))
                    .then_with(|| {
                        clamped_progress(b.progress).total_cmp(&clamped_progress(a.progress))
                    }),
            })
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.hash.cmp(&b.hash))
    });

    let top_torrents: Vec<Value> = ranked
        .into_iter()
        .take(3)
        .map(|(state, torrent)| {
            json!({
                "hash": torrent.hash.trim(),
                "name": torrent.name.trim(),
                "state": state.as_str(),
                "progress_percent": progress_percent(torrent.progress),
                "download_speed": torrent.dlspeed,
                "upload_speed": torrent.upspeed,
            })
        })
        .collect();

    json!({
        "download_speed": transfer.dl_info_speed,
        "upload_speed": transfer.up_info_speed,
        "connection_status": transfer.connection_status,
        "downloading_count": downloading_count,
        "seeding_count": seeding_count,
        "paused_count": paused_count,
        "total_count": total_count,
        "torrents": top_torrents,
    })
}

pub struct QBittorrentWidget {
    client: reqwest::Client,
}

impl QBittorrentWidget {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    async fn authenticate(&self, config: &Config) -> VestaResult<String> {
        let request = self
            .client
            .post(join_url(&config.url, LOGIN_ENDPOINT))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(REFERER, config.url.trim_end_matches('/'))
            .body(encode_login_form(&config.username, &config.password));

        let response = send_checked_with(
            request,
            |error| {
                tracing::warn!(
                    widget = WIDGET_NAME,
                    endpoint = LOGIN_ENDPOINT,
                    %error,
                    "{WIDGET_NAME} request failed"
                );
                VestaError::ApiError {
                    status: StatusCode::BAD_GATEWAY,
                    message: format!(
                        "{WIDGET_NAME} request to {LOGIN_ENDPOINT} failed: could not reach server"
                    ),
                }
            },
            |status| {
                tracing::warn!(
                    widget = WIDGET_NAME,
                    endpoint = LOGIN_ENDPOINT,
                    %status,
                    "{WIDGET_NAME} returned error status"
                );
                VestaError::ApiError {
                    status: StatusCode::BAD_GATEWAY,
                    message: format!(
                        "{WIDGET_NAME} request to {LOGIN_ENDPOINT} failed: HTTP {status}"
                    ),
                }
            },
        )
        .await?;

        let sid_cookie = extract_sid_cookie(response.headers());
        let body = read_bounded_body(response, WIDGET_NAME, LOGIN_ENDPOINT).await?;
        let text = String::from_utf8_lossy(&body);
        match text.trim() {
            "Ok." => sid_cookie.ok_or_else(|| VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: "qBittorrent login succeeded without returning a session cookie."
                    .to_string(),
            }),
            "Fails." => Err(VestaError::ApiError {
                status: StatusCode::BAD_GATEWAY,
                message: "qBittorrent rejected the configured credentials.".to_string(),
            }),
            other => {
                let preview: String = other.chars().take(128).collect();
                tracing::warn!(
                    widget = WIDGET_NAME,
                    endpoint = LOGIN_ENDPOINT,
                    payload = preview,
                    "{WIDGET_NAME} returned an unexpected login response"
                );
                Err(VestaError::ApiError {
                    status: StatusCode::BAD_GATEWAY,
                    message: "qBittorrent returned an unexpected login response.".to_string(),
                })
            }
        }
    }

    async fn fetch_endpoint<T: serde::de::DeserializeOwned>(
        &self,
        config: &Config,
        endpoint: &str,
        cookie: Option<&str>,
    ) -> VestaResult<T> {
        let mut request = self.client.get(join_url(&config.url, endpoint));
        if let Some(cookie) = cookie {
            request = request.header(COOKIE, cookie);
        }
        send_checked_logged(request, WIDGET_NAME, endpoint).await
    }
}

#[async_trait]
impl WidgetHandler for QBittorrentWidget {
    fn name(&self) -> &str {
        WIDGET_NAME
    }

    fn title(&self) -> String {
        WIDGET_NAME.to_string()
    }

    fn description(&self) -> &str {
        "Shows qBittorrent transfer speeds, torrent counts, and active transfers."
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
            url_field("qBittorrent URL", "The base URL of your qBittorrent WebUI."),
            username_field(
                false,
                "Optional WebUI username (leave blank if local auth bypass is enabled).",
            ),
            password_field(
                false,
                "Optional WebUI password. Stored in config.toml; protect that file as a secret.",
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
        let cookie = if config.username.trim().is_empty() {
            None
        } else {
            Some(self.authenticate(&config).await?)
        };

        let (transfer, torrents) = tokio::join!(
            self.fetch_endpoint::<TransferInfo>(&config, TRANSFER_INFO_ENDPOINT, cookie.as_deref()),
            self.fetch_endpoint::<Vec<TorrentEntry>>(
                &config,
                TORRENTS_INFO_ENDPOINT,
                cookie.as_deref()
            ),
        );

        Ok(tile_payload(transfer?, torrents?))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode, header},
        routing::{get, post},
    };
    use reqwest::Client;
    use serde_json::json;

    use crate::error::VestaError;
    use crate::metrics::service::NodeService;
    use crate::widget_system::{WidgetContext, WidgetHandler, WidgetQuery};

    use super::{
        Config, QBittorrentWidget, TorrentEntry, TorrentState, TransferInfo, encode_login_form,
        extract_sid_cookie, progress_percent, tile_payload,
    };

    fn sample_torrent(
        hash: &str,
        name: &str,
        state: &str,
        progress: f64,
        dlspeed: u64,
        upspeed: u64,
    ) -> TorrentEntry {
        TorrentEntry {
            hash: hash.to_string(),
            name: name.to_string(),
            state: state.to_string(),
            progress,
            dlspeed,
            upspeed,
        }
    }

    #[test]
    fn maps_all_qbittorrent_states_including_v5_stopped() {
        for state in [
            "downloading",
            "metaDL",
            "forcedDL",
            "queuedDL",
            "stalledDL",
            "allocating",
        ] {
            assert_eq!(TorrentState::from_raw(state), TorrentState::Downloading);
            assert_eq!(TorrentState::from_raw(state).as_str(), "downloading");
        }

        for state in ["uploading", "forcedUP", "queuedUP", "stalledUP"] {
            assert_eq!(TorrentState::from_raw(state), TorrentState::Seeding);
            assert_eq!(TorrentState::from_raw(state).as_str(), "seeding");
        }

        for state in ["checkingDL", "checkingUP", "checkingResumeData", "moving"] {
            assert_eq!(TorrentState::from_raw(state), TorrentState::Checking);
            assert_eq!(TorrentState::from_raw(state).as_str(), "checking");
        }

        for state in ["error", "missingFiles"] {
            assert_eq!(TorrentState::from_raw(state), TorrentState::Error);
            assert_eq!(TorrentState::from_raw(state).as_str(), "error");
        }

        for state in [
            "pausedDL",
            "pausedUP",
            "stoppedDL",
            "stoppedUP",
            "unknown",
            "",
        ] {
            assert_eq!(TorrentState::from_raw(state), TorrentState::Paused);
            assert_eq!(TorrentState::from_raw(state).as_str(), "paused");
        }
    }

    #[test]
    fn extracts_sid_cookie_from_set_cookie_headers() {
        let mut headers = HeaderMap::new();
        headers.append(header::SET_COOKIE, "theme=dark; Path=/".parse().unwrap());
        headers.append(
            header::SET_COOKIE,
            "SID=abc123==; HttpOnly; Path=/; SameSite=Strict"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            extract_sid_cookie(&headers),
            Some("SID=abc123==".to_string())
        );

        let mut empty_sid = HeaderMap::new();
        empty_sid.append(header::SET_COOKIE, "SID=; Path=/".parse().unwrap());
        assert_eq!(extract_sid_cookie(&empty_sid), None);

        let mut unrelated = HeaderMap::new();
        unrelated.append(header::SET_COOKIE, "OTHER_SID=xyz; Path=/".parse().unwrap());
        assert_eq!(extract_sid_cookie(&unrelated), None);

        assert_eq!(extract_sid_cookie(&HeaderMap::new()), None);
    }

    #[test]
    fn encodes_login_form_with_special_characters() {
        let encoded = encode_login_form("admin&user=1", "p@ss%word=1&2+3 ");
        assert_eq!(
            encoded,
            "username=admin%26user%3D1&password=p%40ss%25word%3D1%262%2B3+"
        );
    }

    #[test]
    fn sorts_top_three_torrents_and_computes_counts() {
        let torrents = vec![
            sample_torrent("h-pause", "Paused.iso", "stoppedUP", 1.0, 0, 0),
            sample_torrent("h-seed-low", "SeedLow.iso", "uploading", 1.0, 0, 500),
            sample_torrent("h-seed-high", "SeedHigh.iso", "stalledUP", 1.0, 0, 9_000),
            sample_torrent("h-check", "Checking.iso", "checkingDL", 0.5, 0, 0),
            sample_torrent("h-err", "Broken.iso", "missingFiles", 0.2, 0, 0),
            sample_torrent("h-dl-slow", "Slow.iso", "downloading", 0.9, 1_000, 0),
            sample_torrent("h-dl-fast-low", "FastLow.iso", "forcedDL", 0.4, 5_000, 0),
            sample_torrent(
                "h-dl-fast-high",
                "FastHigh.iso",
                "downloading",
                0.8124,
                5_000,
                0,
            ),
            sample_torrent("", "MissingHash.iso", "downloading", 0.5, 99_999, 0),
            sample_torrent("h-empty-name", "   ", "downloading", 0.5, 99_999, 0),
        ];

        let payload = tile_payload(
            TransferInfo {
                dl_info_speed: 22_400_000,
                up_info_speed: 4_100_000,
                connection_status: "connected".to_string(),
            },
            torrents,
        );

        assert_eq!(payload["download_speed"], json!(22_400_000));
        assert_eq!(payload["upload_speed"], json!(4_100_000));
        assert_eq!(payload["connection_status"], json!("connected"));
        assert_eq!(payload["downloading_count"], json!(5));
        assert_eq!(payload["seeding_count"], json!(2));
        assert_eq!(payload["paused_count"], json!(1));
        assert_eq!(payload["total_count"], json!(10));

        let rows = payload["torrents"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["hash"], json!("h-dl-fast-high"));
        assert_eq!(rows[0]["progress_percent"], json!(81.2));
        assert_eq!(rows[1]["hash"], json!("h-dl-fast-low"));
        assert_eq!(rows[2]["hash"], json!("h-dl-slow"));

        let fallback_order = tile_payload(
            TransferInfo::default(),
            vec![
                sample_torrent("h-pause", "Paused", "pausedDL", 0.5, 0, 0),
                sample_torrent("h-seed-1", "Seed1", "uploading", 1.0, 0, 100),
                sample_torrent("h-seed-2", "Seed2", "uploading", 1.0, 0, 900),
                sample_torrent("h-check", "Check", "moving", 0.3, 0, 0),
                sample_torrent("h-err", "Err", "error", 0.1, 0, 0),
            ],
        );
        let fallback_hashes: Vec<&str> = fallback_order["torrents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["hash"].as_str().unwrap())
            .collect();
        assert_eq!(fallback_hashes, vec!["h-err", "h-check", "h-seed-2"]);
        assert_eq!(progress_percent(1.5), 100.0);
        assert_eq!(progress_percent(-0.2), 0.0);
        assert_eq!(progress_percent(f64::NAN), 0.0);
    }

    #[test]
    fn title_preserves_qbittorrent_casing() {
        let widget = QBittorrentWidget::new(Client::new());
        assert_eq!(widget.name(), "qBittorrent");
        assert_eq!(widget.title(), "qBittorrent");
    }

    #[tokio::test]
    async fn handle_request_authenticates_and_forwards_sid_cookie() {
        let router = Router::new()
            .route(
                "/api/v2/auth/login",
                post(|headers: HeaderMap, body: String| async move {
                    assert_eq!(
                        headers
                            .get(header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok()),
                        Some("application/x-www-form-urlencoded")
                    );
                    assert!(
                        headers
                            .get(header::REFERER)
                            .and_then(|v| v.to_str().ok())
                            .is_some_and(|referer| referer.starts_with("http://127.0.0.1:")),
                        "expected Referer header"
                    );
                    assert_eq!(body, "username=admin&password=s%26p%3D1%25");
                    (
                        StatusCode::OK,
                        [(header::SET_COOKIE, "SID=session-42; HttpOnly; Path=/")],
                        "Ok.",
                    )
                }),
            )
            .route(
                "/api/v2/transfer/info",
                get(|headers: HeaderMap| async move {
                    if headers.get(header::COOKIE).and_then(|v| v.to_str().ok())
                        != Some("SID=session-42")
                    {
                        return (StatusCode::FORBIDDEN, Json(json!({})));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "dl_info_speed": 18_200_000,
                            "up_info_speed": 120_000,
                            "connection_status": "connected"
                        })),
                    )
                }),
            )
            .route(
                "/api/v2/torrents/info",
                get(|headers: HeaderMap| async move {
                    if headers.get(header::COOKIE).and_then(|v| v.to_str().ok())
                        != Some("SID=session-42")
                    {
                        return (StatusCode::FORBIDDEN, Json(json!([])));
                    }
                    (
                        StatusCode::OK,
                        Json(json!([
                            {
                                "hash": "abc123",
                                "name": "Debian 13.iso",
                                "state": "downloading",
                                "progress": 0.812,
                                "dlspeed": 18_200_000,
                                "upspeed": 120_000
                            },
                            {
                                "hash": "def456",
                                "name": "Arch.iso",
                                "state": "stoppedUP",
                                "progress": 1.0,
                                "dlspeed": 0,
                                "upspeed": 0
                            }
                        ])),
                    )
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = Client::new();
        let nodes = NodeService::start(&[], client.clone());
        let widget = QBittorrentWidget::new(client);

        let payload = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "qbit-1".to_string(),
                },
                Config {
                    url: format!("http://{address}/"),
                    username: "admin".to_string(),
                    password: "s&p=1%".to_string(),
                    refresh_interval: 30,
                },
            )
            .await
            .unwrap();

        nodes.shutdown();
        server.abort();

        assert_eq!(payload["download_speed"], json!(18_200_000));
        assert_eq!(payload["upload_speed"], json!(120_000));
        assert_eq!(payload["connection_status"], json!("connected"));
        assert_eq!(payload["downloading_count"], json!(1));
        assert_eq!(payload["seeding_count"], json!(0));
        assert_eq!(payload["paused_count"], json!(1));
        assert_eq!(payload["total_count"], json!(2));
        assert_eq!(payload["torrents"][0]["hash"], json!("abc123"));
        assert_eq!(payload["torrents"][0]["progress_percent"], json!(81.2));
    }

    #[tokio::test]
    async fn handle_request_maps_fails_login_body_to_bad_gateway() {
        let router = Router::new().route("/api/v2/auth/login", post(|| async { "Fails." }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = Client::new();
        let nodes = NodeService::start(&[], client.clone());
        let widget = QBittorrentWidget::new(client);

        let err = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "qbit-2".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    username: "admin".to_string(),
                    password: "wrong".to_string(),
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
        assert_eq!(message, "qBittorrent rejected the configured credentials.");
    }

    #[tokio::test]
    async fn handle_request_rejects_ok_login_without_sid_cookie() {
        let router = Router::new().route("/api/v2/auth/login", post(|| async { "Ok." }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = Client::new();
        let nodes = NodeService::start(&[], client.clone());
        let widget = QBittorrentWidget::new(client);

        let err = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "qbit-3".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    username: "admin".to_string(),
                    password: "secret".to_string(),
                    refresh_interval: 30,
                },
            )
            .await
            .unwrap_err();

        nodes.shutdown();
        server.abort();

        let VestaError::ApiError { status, .. } = err else {
            panic!("expected ApiError");
        };
        assert_eq!(status, StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn handle_request_skips_login_when_username_is_empty() {
        let login_calls = Arc::new(AtomicUsize::new(0));
        let login_calls_ref = Arc::clone(&login_calls);

        let router = Router::new()
            .route(
                "/api/v2/auth/login",
                post(move || {
                    let calls = Arc::clone(&login_calls_ref);
                    async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        StatusCode::INTERNAL_SERVER_ERROR
                    }
                }),
            )
            .route(
                "/api/v2/transfer/info",
                get(|headers: HeaderMap| async move {
                    assert!(headers.get(header::COOKIE).is_none());
                    Json(json!({
                        "dl_info_speed": 0,
                        "up_info_speed": 2_048,
                        "connection_status": "firewalled"
                    }))
                }),
            )
            .route(
                "/api/v2/torrents/info",
                get(|headers: HeaderMap| async move {
                    assert!(headers.get(header::COOKIE).is_none());
                    Json(json!([
                        {
                            "hash": "seed1",
                            "name": "Fedora.iso",
                            "state": "uploading",
                            "progress": 1.0,
                            "dlspeed": 0,
                            "upspeed": 2_048
                        }
                    ]))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = Client::new();
        let nodes = NodeService::start(&[], client.clone());
        let widget = QBittorrentWidget::new(client);

        let payload = widget
            .handle_request(
                WidgetContext {
                    nodes: nodes.clone(),
                },
                WidgetQuery {
                    id: "qbit-4".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    username: String::new(),
                    password: String::new(),
                    refresh_interval: 30,
                },
            )
            .await
            .unwrap();

        nodes.shutdown();
        server.abort();

        assert_eq!(login_calls.load(Ordering::SeqCst), 0);
        assert_eq!(payload["upload_speed"], json!(2_048));
        assert_eq!(payload["connection_status"], json!("firewalled"));
        assert_eq!(payload["seeding_count"], json!(1));
        assert_eq!(payload["total_count"], json!(1));
        assert_eq!(payload["torrents"][0]["name"], json!("Fedora.iso"));
    }
}
