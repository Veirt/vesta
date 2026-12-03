import * as v from "valibot";
import { WidgetError, WidgetFooter, WidgetRow } from "@/features/widgets/builtins/shared";
import { SonarrPayloadSchema, type WidgetData } from "@/features/widgets/widget-schemas";
import { percentDisplay } from "@/shared/lib/format";

function queueDotClass(status: string): string {
  switch (status.toLowerCase()) {
    case "downloading":
      return "bg-sky-500";
    case "completed":
      return "bg-emerald-500";
    case "warning":
    case "failed":
      return "bg-red-500";
    default:
      return "bg-amber-500";
  }
}

export function SonarrTile({ data }: { data: WidgetData }) {
  const parsed = v.safeParse(SonarrPayloadSchema, data);
  if (!parsed.success) return <WidgetError message="Invalid Sonarr payload." />;

  const payload = parsed.output;
  const queue = payload.queue.slice(0, 3);

  return (
    <div className="flex h-full min-h-0 flex-col gap-1">
      <div className="flex shrink-0 items-baseline gap-2">
        <span className="text-xl font-bold tabular-nums">
          {payload.series_count.toLocaleString()}
        </span>
        <span className="widget-secondary">series</span>
        <span
          className={`ml-auto shrink-0 text-xs tabular-nums ${
            payload.missing_episodes > 0 ? "text-amber-600 dark:text-amber-400" : "widget-secondary"
          }`}
        >
          {payload.missing_episodes.toLocaleString()} missing
        </span>
      </div>
      {queue.length > 0 ? (
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {queue.map((item) => (
            <WidgetRow
              key={item.id}
              dotClassName={queueDotClass(item.status)}
              label={item.title}
              value={percentDisplay(item.progress_percent)}
            />
          ))}
        </div>
      ) : (
        <div className="widget-secondary py-1">Queue idle</div>
      )}
      <WidgetFooter
        left={`${payload.episodes_have.toLocaleString()} / ${payload.episodes_total.toLocaleString()} episodes`}
        right={`${payload.queued_count.toLocaleString()} queued`}
      />
    </div>
  );
}
