import type { ComponentType } from "react";
import { AdGuardTile } from "@/features/widgets/builtins/adguard-tile";
import { ClockTile } from "@/features/widgets/builtins/clock-tile";
import { JellyfinTile } from "@/features/widgets/builtins/jellyfin-tile";
import { ProwlarrTile } from "@/features/widgets/builtins/prowlarr-tile";
import { QuickLinksTile } from "@/features/widgets/builtins/quick-links-tile";
import { SonarrCalendarTile } from "@/features/widgets/builtins/sonarr-calendar-tile";
import { SystemStatsTile } from "@/features/widgets/builtins/system-stats-tile";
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
};

export const BUILTIN_WIDGET_NAMES = Object.keys(BUILTIN_WIDGETS);

export function previewData(name: string): WidgetData {
  return BUILTIN_WIDGETS[name]?.preview ?? {};
}
