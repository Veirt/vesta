import type { ComponentType } from "react";
import { AdGuardTile } from "@/features/widgets/builtins/adguard-tile";
import { ClockTile } from "@/features/widgets/builtins/clock-tile";
import { JellyfinOverviewTile } from "@/features/widgets/builtins/jellyfin-overview-tile";
import { JellyfinTile } from "@/features/widgets/builtins/jellyfin-tile";
import { ProwlarrTile } from "@/features/widgets/builtins/prowlarr-tile";
import { QBittorrentTile } from "@/features/widgets/builtins/qbittorrent-tile";
import { QuickLinksTile } from "@/features/widgets/builtins/quick-links-tile";
import { SeerrTile } from "@/features/widgets/builtins/seerr-tile";
import { SonarrCalendarTile } from "@/features/widgets/builtins/sonarr-calendar-tile";
import { SonarrTile } from "@/features/widgets/builtins/sonarr-tile";
import { SystemStatsTile } from "@/features/widgets/builtins/system-stats-tile";
import { TransmissionTile } from "@/features/widgets/builtins/transmission-tile";
import { WeatherTile } from "@/features/widgets/builtins/weather-tile";
import type { WidgetData } from "@/features/widgets/widget-schemas";

export type BuiltinWidgetDefinition = {
  Component: ComponentType<{ data: WidgetData }>;
  preview: WidgetData;
  hideFrameTitle?: boolean;
};

export const BUILTIN_WIDGETS: Record<string, BuiltinWidgetDefinition> = {
  Clock: {
    Component: ClockTile,
    preview: {
      timestamp: "2026-11-14T12:34:56.000Z",
      time_zone: "UTC",
    },
  },
  QuickLinks: {
    Component: QuickLinksTile,
    preview: {
      links: [
        { title: "Documentation", url: "#", icon: null },
        { title: "Status page", url: "#", icon: null },
      ],
    },
  },
  SystemStats: {
    Component: SystemStatsTile,
    preview: {
      name: "Home server",
      stats: {
        cpu_usage_percent: 18.4,
        memory: { used_bytes: 3_221_225_472, total_bytes: 8_589_934_592, usage_percent: 37.5 },
        disk: {
          mount: "/",
          used_bytes: 322_122_547_200,
          total_bytes: 1_099_511_627_776,
          usage_percent: 29.3,
        },
        load: { one: 0.42 },
        uptime_secs: 138_240,
      },
    },
  },
  Weather: {
    Component: WeatherTile,
    preview: {
      latitude: 37.77,
      longitude: -122.42,
      units: "celsius",
      current: {
        temperature: 18,
        apparent_temperature: 17,
        relative_humidity: 62,
        description: "Partly cloudy",
        icon: "⛅",
        wind_speed: 12,
        wind_direction: "NW",
      },
    },
  },
  SonarrCalendar: {
    Component: SonarrCalendarTile,
    preview: {
      calendar_url: "#",
      entries: [
        {
          date: "2026-11-14",
          series_url: "#",
          title: "Example series",
          season_number: 2,
          episode_number: 4,
          air_time: "20:30",
          status: "unaired",
        },
      ],
    },
  },
  JellyfinRandomShow: {
    Component: JellyfinTile,
    hideFrameTitle: true,
    preview: {
      display: "backdrop",
      title: "Example show",
      series_url: "#",
      poster_url: null,
      backdrop_url: null,
    },
  },
  Prowlarr: {
    Component: ProwlarrTile,
    preview: {
      indexers: [
        { name: "Example tracker", enable: true, queries: 128, grabs: 42 },
        { name: "Backup tracker", enable: true, queries: 96, grabs: 17 },
        { name: "Broken tracker", enable: true, queries: 31, grabs: 0, failed_queries: 7 },
        { name: "Retired tracker", enable: false, queries: 0, grabs: 0 },
      ],
      totals: { queries: 255, grabs: 59, average_response_time: 124.7 },
    },
  },
  AdGuard: {
    Component: AdGuardTile,
    preview: {
      num_dns_queries: 48213,
      num_blocked_filtering: 6894,
      blocked_percent: 14.3,
      num_replaced_parental: 12,
      num_replaced_safebrowsing: 3,
      avg_processing_time: 0.021,
      top_blocked_domains: [
        { domain: "ads.example.com", count: 4120 },
        { domain: "tracker.example.net", count: 1877 },
        { domain: "telemetry.example.org", count: 897 },
      ],
      version: "0.107.44",
      protection_enabled: true,
      running: true,
      filters_count: 2,
      rules_count: 104213,
    },
  },
  Jellyfin: {
    Component: JellyfinOverviewTile,
    preview: {
      active_streams: 2,
      transcoding_streams: 1,
      movies: 412,
      series: 86,
      episodes: 3240,
      sessions: [
        {
          user: "alex",
          title: "Severance · S02E01",
          client: "Jellyfin Web",
          paused: false,
          transcoding: false,
        },
        {
          user: "sam",
          title: "Dune: Part Two",
          client: "Apple TV",
          paused: true,
          transcoding: true,
        },
      ],
    },
  },
  Seerr: {
    Component: SeerrTile,
    preview: {
      pending: 3,
      approved: 12,
      processing: 2,
      available: 148,
      total: 165,
      recent: [
        {
          id: 42,
          title: "Dune: Part Two",
          media_type: "movie",
          status: "pending",
          requested_by: "alex",
        },
        {
          id: 41,
          title: "Andor",
          media_type: "tv",
          status: "processing",
          requested_by: "sam",
        },
        {
          id: 40,
          title: "Blade Runner 2049",
          media_type: "movie",
          status: "available",
          requested_by: "morgan",
        },
      ],
    },
  },
  Sonarr: {
    Component: SonarrTile,
    preview: {
      series_count: 84,
      monitored_series: 72,
      episodes_have: 2840,
      episodes_total: 2910,
      missing_episodes: 14,
      queued_count: 2,
      queue: [
        {
          id: 1,
          title: "Severance · S02E05",
          status: "downloading",
          progress_percent: 64.5,
          timeleft: "00:04:12",
        },
        {
          id: 2,
          title: "Andor · S02E03",
          status: "queued",
          progress_percent: 12.0,
          timeleft: null,
        },
      ],
    },
  },
  Transmission: {
    Component: TransmissionTile,
    preview: {
      download_speed: 14_820_000,
      upload_speed: 2_150_000,
      active_count: 3,
      downloading_count: 2,
      seeding_count: 18,
      paused_count: 1,
      total_count: 21,
      torrents: [
        {
          id: 1,
          name: "Ubuntu 24.04.iso",
          state: "downloading",
          progress_percent: 72.4,
          download_speed: 10_240_000,
          upload_speed: 512_000,
        },
        {
          id: 2,
          name: "Fedora Workstation 42.iso",
          state: "seeding",
          progress_percent: 100,
          download_speed: 0,
          upload_speed: 1_638_000,
        },
      ],
    },
  },
  qBittorrent: {
    Component: QBittorrentTile,
    preview: {
      download_speed: 22_400_000,
      upload_speed: 4_100_000,
      connection_status: "connected",
      downloading_count: 2,
      seeding_count: 34,
      paused_count: 2,
      total_count: 38,
      torrents: [
        {
          hash: "abc123",
          name: "Debian 13.iso",
          state: "downloading",
          progress_percent: 81.2,
          download_speed: 18_200_000,
          upload_speed: 120_000,
        },
        {
          hash: "def456",
          name: "Arch Linux 2026.iso",
          state: "seeding",
          progress_percent: 100,
          download_speed: 0,
          upload_speed: 3_980_000,
        },
      ],
    },
  },
};

export const BUILTIN_WIDGET_NAMES = Object.keys(BUILTIN_WIDGETS);

export function previewData(name: string): WidgetData {
  return BUILTIN_WIDGETS[name]?.preview ?? {};
}
