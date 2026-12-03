import * as v from "valibot";
import { WidgetError, WidgetFooter, WidgetRow } from "@/features/widgets/builtins/shared";
import { JellyfinPayloadSchema, type WidgetData } from "@/features/widgets/widget-schemas";

export function JellyfinOverviewTile({ data }: { data: WidgetData }) {
  const parsed = v.safeParse(JellyfinPayloadSchema, data);
  if (!parsed.success) return <WidgetError message="Invalid Jellyfin payload." />;

  const payload = parsed.output;
  const sessions = payload.sessions.slice(0, 3);
  const streamLabel =
    payload.active_streams === 0
      ? "Idle"
      : payload.active_streams === 1
        ? "active stream"
        : "active streams";

  return (
    <div className="flex h-full min-h-0 flex-col gap-1">
      <div className="flex shrink-0 items-baseline gap-2">
        <span className="text-xl font-bold tabular-nums">
          {payload.active_streams.toLocaleString()}
        </span>
        <span className="widget-secondary">{streamLabel}</span>
        {payload.transcoding_streams > 0 ? (
          <span className="widget-secondary ml-auto shrink-0 tabular-nums">
            {payload.transcoding_streams.toLocaleString()} transcoding
          </span>
        ) : null}
      </div>
      {sessions.length === 0 ? (
        <div className="widget-secondary py-1">No active streams</div>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {sessions.map((session) => (
            <WidgetRow
              key={`${session.user}-${session.title}-${session.client}`}
              dotClassName={session.paused ? "bg-amber-500" : "bg-emerald-500"}
              label={session.title}
              value={session.transcoding ? `${session.user} · Transcode` : session.user}
            />
          ))}
        </div>
      )}
      <WidgetFooter
        left={`${payload.movies.toLocaleString()} movies · ${payload.series.toLocaleString()} shows`}
        right={`${payload.episodes.toLocaleString()} eps`}
      />
    </div>
  );
}
