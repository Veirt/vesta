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

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesStatistics {
    #[serde(default)]
    episode_file_count: u64,
    #[serde(default)]
    episode_count: u64,
    #[serde(default)]
    total_episode_count: u64,
}

#[derive(Clone, Debug, Deserialize)]
struct SeriesEntry {
    #[serde(default)]
    monitored: bool,
    #[serde(default)]
    statistics: Option<SeriesStatistics>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct LibrarySummary {
    series_count: u64,
    monitored_series: u64,
    episodes_have: u64,
    episodes_total: u64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PagedTotal {
    #[serde(default)]
    total_records: u64,
}

#[derive(Debug, Default, Deserialize)]
struct QueueSeries {
    #[serde(default)]
    title: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueueEpisode {
    #[serde(default)]
    season_number: Option<u32>,
    #[serde(default)]
    episode_number: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueueRecord {
    id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    size: Option<f64>,
    #[serde(default)]
    sizeleft: Option<f64>,
    #[serde(default)]
    timeleft: Option<String>,
    #[serde(default)]
    series: Option<QueueSeries>,
    #[serde(default)]
    episode: Option<QueueEpisode>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueuePage {
    #[serde(default)]
    total_records: u64,
    #[serde(default)]
    records: Vec<QueueRecord>,
}

#[derive(Debug, Serialize, PartialEq)]
struct QueueItem {
    id: u64,
    title: String,
    status: String,
    progress_percent: f64,
    timeleft: Option<String>,
}

pub struct SonarrWidget {
    client: reqwest::Client,
}

impl SonarrWidget {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

fn summarize_series(series: &[SeriesEntry]) -> LibrarySummary {
    let mut summary = LibrarySummary {
        series_count: series.len() as u64,
        ..LibrarySummary::default()
    };
    for entry in series {
        if entry.monitored {
            summary.monitored_series = summary.monitored_series.saturating_add(1);
        }
        if let Some(stats) = &entry.statistics {
            summary.episodes_have = summary
                .episodes_have
                .saturating_add(stats.episode_file_count);
            let total = if stats.episode_count > 0 {
                stats.episode_count
            } else {
                stats.total_episode_count
            };
            summary.episodes_total = summary.episodes_total.saturating_add(total);
        }
    }
    summary
}

fn calculate_progress(size: f64, sizeleft: f64) -> f64 {
    if !size.is_finite() || size <= 0.0 {
        return 0.0;
    }
    let remaining = if sizeleft.is_finite() { sizeleft } else { size };
    let downloaded = (size - remaining).clamp(0.0, size);
    ((downloaded / size) * 1000.0).round() / 10.0
}

fn format_queue_title(record: &QueueRecord) -> String {
    if let (Some(series), Some(episode)) = (&record.series, &record.episode)
        && let (Some(season), Some(number)) = (episode.season_number, episode.episode_number)
    {
        let series_title = series.title.trim();
        if !series_title.is_empty() {
            return format!("{series_title} · S{season:02}E{number:02}");
        }
    }
    record
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Download")
        .to_string()
}

fn build_queue_items(records: Vec<QueueRecord>) -> Vec<QueueItem> {
    records
        .into_iter()
        .take(3)
        .map(|record| {
            let title = format_queue_title(&record);
            let status = record
                .status
                .as_deref()
                .map(str::trim)
                .filter(|status| !status.is_empty())
                .map(str::to_lowercase)
                .unwrap_or_else(|| "queued".to_string());
            let progress_percent =
                calculate_progress(record.size.unwrap_or(0.0), record.sizeleft.unwrap_or(0.0));
            let timeleft = record
                .timeleft
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            QueueItem {
                id: record.id,
                title,
                status,
                progress_percent,
                timeleft,
            }
        })
        .collect()
}

#[async_trait]
impl WidgetHandler for SonarrWidget {
    fn name(&self) -> &str {
        "Sonarr"
    }

    fn description(&self) -> &str {
        "Shows Sonarr library totals, missing episodes, and active download queue."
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
            url_field("Sonarr URL", "The base URL of your Sonarr server."),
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
        let (series, missing, queue) = tokio::join!(
            send_checked_logged::<Vec<SeriesEntry>>(
                get_with_api_key(&self.client, &config.url, "/api/v3/series", &config.key),
                "Sonarr",
                "/api/v3/series",
            ),
            send_checked_logged::<PagedTotal>(
                get_with_api_key(
                    &self.client,
                    &config.url,
                    "/api/v3/wanted/missing",
                    &config.key,
                )
                .query(&[("page", "1"), ("pageSize", "1")]),
                "Sonarr",
                "/api/v3/wanted/missing",
            ),
            send_checked_logged::<QueuePage>(
                get_with_api_key(&self.client, &config.url, "/api/v3/queue", &config.key).query(&[
                    ("page", "1"),
                    ("pageSize", "5"),
                    ("includeSeries", "true"),
                    ("includeEpisode", "true"),
                ]),
                "Sonarr",
                "/api/v3/queue",
            ),
        );

        let summary = summarize_series(&series?);
        let missing = missing?;
        let queue = queue?;
        let queue_items = build_queue_items(queue.records);

        Ok(json!({
            "series_count": summary.series_count,
            "monitored_series": summary.monitored_series,
            "episodes_have": summary.episodes_have,
            "episodes_total": summary.episodes_total,
            "missing_episodes": missing.total_records,
            "queued_count": queue.total_records,
            "queue": queue_items,
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::{
        Json, Router,
        extract::{Query, State},
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::get,
    };
    use serde_json::json;
    use tokio::sync::Barrier;

    use crate::error::VestaError;
    use crate::widget_system::{WidgetContext, WidgetHandler, WidgetQuery};

    use super::{
        Config, LibrarySummary, QueueItem, QueueRecord, SeriesEntry, SonarrWidget,
        build_queue_items, calculate_progress, format_queue_title, summarize_series,
    };

    const EXPECTED_API_KEY: &str = "test-sonarr-key";

    fn has_valid_api_key(headers: &HeaderMap) -> bool {
        headers
            .get("x-api-key")
            .and_then(|value| value.to_str().ok())
            == Some(EXPECTED_API_KEY)
    }

    #[test]
    fn summarizes_series_statistics_using_episode_count_with_total_fallback() {
        let entries: Vec<SeriesEntry> = serde_json::from_value(json!([
            {
                "monitored": true,
                "statistics": {
                    "episodeFileCount": 19,
                    "episodeCount": 20,
                    "totalEpisodeCount": 24
                }
            },
            {
                "monitored": true,
                "statistics": {
                    "episodeFileCount": 0,
                    "episodeCount": 0,
                    "totalEpisodeCount": 8
                }
            },
            {
                "monitored": false,
                "statistics": {
                    "episodeFileCount": 10,
                    "episodeCount": 10,
                    "totalEpisodeCount": 12
                }
            },
            {
                "monitored": false,
                "statistics": null
            }
        ]))
        .unwrap();

        assert_eq!(
            summarize_series(&entries),
            LibrarySummary {
                series_count: 4,
                monitored_series: 2,
                episodes_have: 29,
                episodes_total: 38,
            }
        );
        assert_eq!(summarize_series(&[]), LibrarySummary::default());
    }

    #[test]
    fn calculates_clamped_progress_rounded_to_one_decimal() {
        assert!((calculate_progress(1000.0, 355.0) - 64.5).abs() < f64::EPSILON);
        assert!((calculate_progress(3.0, 1.0) - 66.7).abs() < f64::EPSILON);
        assert!((calculate_progress(0.0, 0.0) - 0.0).abs() < f64::EPSILON);
        assert!((calculate_progress(-10.0, 0.0) - 0.0).abs() < f64::EPSILON);
        assert!((calculate_progress(100.0, 150.0) - 0.0).abs() < f64::EPSILON);
        assert!((calculate_progress(100.0, -25.0) - 100.0).abs() < f64::EPSILON);
        assert!((calculate_progress(f64::NAN, 10.0) - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn formats_queue_titles_and_normalizes_items() {
        let records: Vec<QueueRecord> = serde_json::from_value(json!([
            {
                "id": 1,
                "title": "Severance.S02E05.1080p",
                "status": "Downloading",
                "size": 1000.0,
                "sizeleft": 355.0,
                "timeleft": "00:04:12",
                "series": { "title": "Severance" },
                "episode": { "seasonNumber": 2, "episodeNumber": 5 }
            },
            {
                "id": 2,
                "title": "Raw.Release.Name",
                "status": "  ",
                "size": 0.0,
                "sizeleft": 0.0,
                "timeleft": ""
            },
            {
                "id": 3,
                "title": "   ",
                "status": "Warning",
                "size": 200.0,
                "sizeleft": 250.0,
                "timeleft": "   ",
                "series": { "title": "" },
                "episode": { "seasonNumber": 1, "episodeNumber": 1 }
            },
            {
                "id": 4,
                "title": "Fourth.Should.Be.Trimmed",
                "status": "queued",
                "size": 100.0,
                "sizeleft": 50.0
            }
        ]))
        .unwrap();

        assert_eq!(format_queue_title(&records[0]), "Severance · S02E05");
        assert_eq!(format_queue_title(&records[1]), "Raw.Release.Name");
        assert_eq!(format_queue_title(&records[2]), "Download");

        let items = build_queue_items(records);
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[0],
            QueueItem {
                id: 1,
                title: "Severance · S02E05".to_string(),
                status: "downloading".to_string(),
                progress_percent: 64.5,
                timeleft: Some("00:04:12".to_string()),
            }
        );
        assert_eq!(
            items[1],
            QueueItem {
                id: 2,
                title: "Raw.Release.Name".to_string(),
                status: "queued".to_string(),
                progress_percent: 0.0,
                timeleft: None,
            }
        );
        assert_eq!(
            items[2],
            QueueItem {
                id: 3,
                title: "Download".to_string(),
                status: "warning".to_string(),
                progress_percent: 0.0,
                timeleft: None,
            }
        );
    }

    #[tokio::test]
    async fn handle_request_fetches_all_endpoints_in_parallel_and_maps_401_to_bad_gateway() {
        let barrier = Arc::new(Barrier::new(3));

        let router = Router::new()
            .route(
                "/api/v3/series",
                get(
                    |State(barrier): State<Arc<Barrier>>, headers: HeaderMap| async move {
                        if !has_valid_api_key(&headers) {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        tokio::time::timeout(Duration::from_secs(2), barrier.wait())
                            .await
                            .expect("series request should execute in parallel");
                        Json(json!([
                            {
                                "monitored": true,
                                "statistics": {
                                    "episodeFileCount": 40,
                                    "episodeCount": 42,
                                    "totalEpisodeCount": 50
                                }
                            },
                            {
                                "monitored": false,
                                "statistics": {
                                    "episodeFileCount": 12,
                                    "episodeCount": 0,
                                    "totalEpisodeCount": 12
                                }
                            }
                        ]))
                        .into_response()
                    },
                ),
            )
            .route(
                "/api/v3/wanted/missing",
                get(
                    |State(barrier): State<Arc<Barrier>>,
                     headers: HeaderMap,
                     Query(params): Query<HashMap<String, String>>| async move {
                        if !has_valid_api_key(&headers) {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        assert_eq!(params.get("page").map(String::as_str), Some("1"));
                        assert_eq!(params.get("pageSize").map(String::as_str), Some("1"));
                        tokio::time::timeout(Duration::from_secs(2), barrier.wait())
                            .await
                            .expect("missing request should execute in parallel");
                        Json(json!({ "totalRecords": 14 })).into_response()
                    },
                ),
            )
            .route(
                "/api/v3/queue",
                get(
                    |State(barrier): State<Arc<Barrier>>,
                     headers: HeaderMap,
                     Query(params): Query<HashMap<String, String>>| async move {
                        if !has_valid_api_key(&headers) {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        assert_eq!(params.get("page").map(String::as_str), Some("1"));
                        assert_eq!(params.get("pageSize").map(String::as_str), Some("5"));
                        assert_eq!(
                            params.get("includeSeries").map(String::as_str),
                            Some("true")
                        );
                        assert_eq!(
                            params.get("includeEpisode").map(String::as_str),
                            Some("true")
                        );
                        tokio::time::timeout(Duration::from_secs(2), barrier.wait())
                            .await
                            .expect("queue request should execute in parallel");
                        Json(json!({
                            "totalRecords": 4,
                            "records": [
                                {
                                    "id": 1,
                                    "title": "Severance.S02E05.1080p",
                                    "status": "Downloading",
                                    "size": 1000.0,
                                    "sizeleft": 355.0,
                                    "timeleft": "00:04:12",
                                    "series": { "title": "Severance" },
                                    "episode": { "seasonNumber": 2, "episodeNumber": 5 }
                                },
                                {
                                    "id": 2,
                                    "title": "Fallback.Episode.Title",
                                    "status": "Queued",
                                    "size": 500.0,
                                    "sizeleft": 500.0,
                                    "timeleft": ""
                                },
                                {
                                    "id": 3,
                                    "title": "Completed.Episode",
                                    "status": "Completed",
                                    "size": 500.0,
                                    "sizeleft": 0.0,
                                    "timeleft": "00:00:00"
                                },
                                {
                                    "id": 4,
                                    "title": "Ignored.Fourth.Item",
                                    "status": "Queued",
                                    "size": 500.0,
                                    "sizeleft": 500.0
                                }
                            ]
                        }))
                        .into_response()
                    },
                ),
            )
            .with_state(barrier);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = reqwest::Client::new();
        let nodes = crate::metrics::service::NodeService::start(&[], client.clone());
        let ctx = WidgetContext {
            nodes: nodes.clone(),
        };
        let widget = SonarrWidget::new(client);

        let payload = widget
            .handle_request(
                ctx.clone(),
                WidgetQuery {
                    id: "sonarr-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    key: EXPECTED_API_KEY.to_string(),
                    refresh_interval: 60,
                },
            )
            .await
            .unwrap();

        assert_eq!(payload["series_count"], json!(2));
        assert_eq!(payload["monitored_series"], json!(1));
        assert_eq!(payload["episodes_have"], json!(52));
        assert_eq!(payload["episodes_total"], json!(54));
        assert_eq!(payload["missing_episodes"], json!(14));
        assert_eq!(payload["queued_count"], json!(4));
        assert_eq!(
            payload["queue"],
            json!([
                {
                    "id": 1,
                    "title": "Severance · S02E05",
                    "status": "downloading",
                    "progress_percent": 64.5,
                    "timeleft": "00:04:12"
                },
                {
                    "id": 2,
                    "title": "Fallback.Episode.Title",
                    "status": "queued",
                    "progress_percent": 0.0,
                    "timeleft": null
                },
                {
                    "id": 3,
                    "title": "Completed.Episode",
                    "status": "completed",
                    "progress_percent": 100.0,
                    "timeleft": "00:00:00"
                }
            ])
        );

        let unauthorized_error = widget
            .handle_request(
                ctx,
                WidgetQuery {
                    id: "sonarr-1".to_string(),
                },
                Config {
                    url: format!("http://{address}"),
                    key: "wrong-key".to_string(),
                    refresh_interval: 60,
                },
            )
            .await
            .unwrap_err();

        server.abort();
        nodes.shutdown();

        let VestaError::ApiError { status, message } = unauthorized_error else {
            panic!("expected ApiError");
        };
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(message.contains("HTTP 401"), "{message}");
    }
}
