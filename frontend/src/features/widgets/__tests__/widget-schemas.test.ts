import * as v from "valibot";
import { describe, expect, it } from "vite-plus/test";
import { BUILTIN_WIDGET_NAMES, previewData } from "@/features/widgets/builtins";
import {
  AdGuardPayloadSchema,
  buildPluginAssetUrl,
  ClockPayloadSchema,
  JellyfinPayloadSchema,
  JellyfinRandomShowPayloadSchema,
  parsePluginWidgetName,
  PluginWidgetPayloadSchema,
  ProwlarrPayloadSchema,
  QBittorrentPayloadSchema,
  QuickLinksPayloadSchema,
  SeerrPayloadSchema,
  SonarrCalendarPayloadSchema,
  SonarrPayloadSchema,
  SystemStatsPayloadSchema,
  TransmissionPayloadSchema,
  WeatherPayloadSchema,
} from "@/features/widgets/widget-schemas";

describe("widget schemas and plugin helpers", () => {
  it("parses valid Plugin:<plugin>:<widget> identifiers and rejects malformed ones", () => {
    expect(parsePluginWidgetName("Plugin:hello-world:counter")).toEqual({
      pluginId: "hello-world",
      widgetId: "counter",
    });
    expect(parsePluginWidgetName("Clock")).toBeNull();
    expect(parsePluginWidgetName("Plugin:missing-widget:")).toBeNull();
    expect(parsePluginWidgetName("Plugin::counter")).toBeNull();
  });

  it("encodes plugin asset URL segments safely", () => {
    expect(buildPluginAssetUrl("hello-world", "dist/my widget.html")).toBe(
      "/api/plugins/hello-world/assets/dist/my%20widget.html",
    );
  });

  it("decodes plugin widget payloads and provides preview fixtures for builtins", () => {
    const parsed = v.parse(PluginWidgetPayloadSchema, {
      entry: "index.html",
      config: { label: "Counter", start_value: 3 },
    });
    expect(parsed.entry).toBe("index.html");
    expect(parsed.config).toEqual({ label: "Counter", start_value: 3 });

    const schemas = {
      Clock: ClockPayloadSchema,
      QuickLinks: QuickLinksPayloadSchema,
      SystemStats: SystemStatsPayloadSchema,
      Weather: WeatherPayloadSchema,
      SonarrCalendar: SonarrCalendarPayloadSchema,
      JellyfinRandomShow: JellyfinRandomShowPayloadSchema,
      Prowlarr: ProwlarrPayloadSchema,
      AdGuard: AdGuardPayloadSchema,
      Jellyfin: JellyfinPayloadSchema,
      Seerr: SeerrPayloadSchema,
      Sonarr: SonarrPayloadSchema,
      Transmission: TransmissionPayloadSchema,
      qBittorrent: QBittorrentPayloadSchema,
    } as const;

    expect([...BUILTIN_WIDGET_NAMES].sort()).toEqual(Object.keys(schemas).sort());
    for (const [name, schema] of Object.entries(schemas)) {
      const fixture = previewData(name);
      expect(Object.keys(fixture).length).toBeGreaterThan(0);
      expect(v.safeParse(schema, fixture).success, `${name} preview matches schema`).toBe(true);
    }
  });
});
