use async_trait::async_trait;
use chrono::{DateTime, Duration, Local, Utc};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::error::VestaResult;
use crate::http_client::{encode_path_segment, get_with_api_key, join_url, send_checked_logged};
use crate::widget_system::{
    WidgetContext, WidgetField, WidgetHandler, WidgetQuery, api_key_field, url_field,
};

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub url: String,
    pub key: String,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Series {
    title: String,
    title_slug: String,
    #[serde(default)]
    runtime: i64,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct CalendarEntry {
    #[serde(default)]
    id: Option<u64>,
    series_id: u32,
    season_number: u32,
    episode_number: u32,
    air_date_utc: DateTime<Utc>,
    series: Series,
    has_file: bool,
    #[serde(skip_deserializing)]
    is_downloading: bool,
}

type Calendar = Vec<CalendarEntry>;

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct DownloadRecord {
    #[serde(default)]
    episode_id: Option<u64>,
    #[serde(default)]
    series_id: Option<u32>,
}

#[derive(Deserialize, Debug)]
struct DownloadQueue {
    #[serde(default)]
    records: Vec<DownloadRecord>,
}

pub struct SonarrCalendarWidget {
    client: Client,
}

impl SonarrCalendarWidget {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    async fn fetch_calendar(&self, config: &Config) -> VestaResult<Calendar> {
        let today = Utc::now();
        let day_after_tomorrow = today + Duration::days(2);
        let params = [
            ("unmonitored", "false"),
            ("includeSeries", "true"),
            ("start", &today.format("%Y-%m-%d").to_string()),
            ("end", &day_after_tomorrow.format("%Y-%m-%d").to_string()),
        ];

        send_checked_logged(
            get_with_api_key(&self.client, &config.url, "/api/v3/calendar", &config.key)
                .query(&params),
            "Sonarr",
            "/api/v3/calendar",
        )
        .await
    }

    async fn fetch_download_queue(&self, config: &Config) -> VestaResult<DownloadQueue> {
        send_checked_logged(
            get_with_api_key(&self.client, &config.url, "/api/v3/queue", &config.key),
            "Sonarr",
            "/api/v3/queue",
        )
        .await
    }
}

fn mark_downloading(calendar: &mut [CalendarEntry], records: &[DownloadRecord]) {
    let episode_ids: HashSet<u64> = records.iter().filter_map(|r| r.episode_id).collect();
    let fallback_series_ids: HashSet<u32> = records
        .iter()
        .filter(|r| r.episode_id.is_none())
        .filter_map(|r| r.series_id)
        .collect();

    for entry in calendar {
        entry.is_downloading = entry.id.is_some_and(|id| episode_ids.contains(&id))
            || fallback_series_ids.contains(&entry.series_id);
    }
}

fn format_time(date: &DateTime<Utc>) -> String {
    date.with_timezone(&Local).format("%H:%M").to_string()
}

fn format_air_time(entry: &CalendarEntry) -> String {
    let end = entry.air_date_utc + Duration::minutes(entry.series.runtime);
    format!(
        "{} - {}",
        format_time(&entry.air_date_utc),
        format_time(&end)
    )
}

fn entry_class(entry: &CalendarEntry, now: &DateTime<Utc>) -> &'static str {
    let aired_at = entry.air_date_utc + Duration::minutes(entry.series.runtime);
    if *now < entry.air_date_utc {
        "unaired"
    } else if entry.is_downloading {
        "downloading"
    } else if entry.has_file {
        "downloaded"
    } else if *now <= aired_at {
        "airing"
    } else {
        "missing"
    }
}

#[async_trait]
impl WidgetHandler for SonarrCalendarWidget {
    fn name(&self) -> &str {
        "SonarrCalendar"
    }

    fn description(&self) -> &str {
        "Shows upcoming Sonarr episodes and download status."
    }

    fn default_size(&self) -> (u8, u8) {
        (4, 4)
    }

    fn min_size(&self) -> (u8, u8) {
        (3, 3)
    }

    fn fields(&self) -> Vec<WidgetField> {
        vec![
            url_field("Sonarr URL", "The base URL of your Sonarr server."),
            api_key_field("Stored in config.toml; protect that file as a secret."),
        ]
    }

    type Config = Config;

    async fn handle_request(
        &self,
        _ctx: WidgetContext,
        _query: WidgetQuery,
        config: Config,
    ) -> VestaResult<Value> {
        let (calendar, queue) = tokio::join!(
            self.fetch_calendar(&config),
            self.fetch_download_queue(&config),
        );
        let mut calendar = calendar?;
        let queue = queue?;
        mark_downloading(&mut calendar, &queue.records);

        let now = Utc::now();
        let entries = calendar
            .iter()
            .map(|entry| {
                let slug = encode_path_segment(&entry.series.title_slug);
                json!({
                    "date": entry.air_date_utc.with_timezone(&Local).format("%Y-%m-%d").to_string(),
                    "series_url": join_url(&config.url, &format!("/series/{slug}")),
                    "title": entry.series.title,
                    "season_number": entry.season_number,
                    "episode_number": entry.episode_number,
                    "air_time": format_air_time(entry),
                    "status": entry_class(entry, &now),
                })
            })
            .collect::<Vec<_>>();

        Ok(json!({
            "calendar_url": join_url(&config.url, "/calendar"),
            "entries": entries,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{CalendarEntry, DownloadRecord, mark_downloading};
    use serde_json::json;

    #[test]
    fn parses_year_based_seasons_and_matches_queue_by_episode_id() {
        let mut entries: Vec<CalendarEntry> = serde_json::from_value(json!([
            {
                "id": 101,
                "seriesId": 7,
                "seasonNumber": 2026,
                "episodeNumber": 12,
                "airDateUtc": "2026-11-14T20:00:00Z",
                "series": { "title": "Daily Show", "titleSlug": "daily-show", "runtime": 30 },
                "hasFile": false
            },
            {
                "id": 102,
                "seriesId": 7,
                "seasonNumber": 2026,
                "episodeNumber": 13,
                "airDateUtc": "2026-11-15T20:00:00Z",
                "series": { "title": "Daily Show", "titleSlug": "daily-show", "runtime": 30 },
                "hasFile": false
            }
        ]))
        .unwrap();

        let records: Vec<DownloadRecord> = serde_json::from_value(json!([
            { "episodeId": 101, "seriesId": 7 }
        ]))
        .unwrap();

        mark_downloading(&mut entries, &records);
        assert_eq!(entries[0].season_number, 2026);
        assert!(entries[0].is_downloading);
        assert!(!entries[1].is_downloading);
    }
}
