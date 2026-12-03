import * as v from "valibot";
import { WidgetError, WidgetFooter, WidgetRow } from "@/features/widgets/builtins/shared";
import { SeerrPayloadSchema, type WidgetData } from "@/features/widgets/widget-schemas";

type SeerrStatus = v.InferOutput<typeof SeerrPayloadSchema>["recent"][number]["status"];

function statusDotClassName(status: SeerrStatus): string {
  switch (status) {
    case "pending":
      return "bg-amber-500";
    case "processing":
    case "approved":
      return "bg-sky-500";
    case "available":
      return "bg-emerald-500";
    case "declined":
    case "failed":
      return "bg-red-500";
  }
}

export function SeerrTile({ data }: { data: WidgetData }) {
  const parsed = v.safeParse(SeerrPayloadSchema, data);
  if (!parsed.success) return <WidgetError message="Invalid Seerr payload." />;

  const payload = parsed.output;
  const recent = payload.recent.slice(0, 3);

  return (
    <div className="flex h-full min-h-0 flex-col gap-1">
      <div className="flex shrink-0 items-baseline gap-2">
        <span
          className={
            payload.pending > 0
              ? "text-xl font-bold tabular-nums text-amber-600 dark:text-amber-400"
              : "text-xl font-bold tabular-nums"
          }
        >
          {payload.pending.toLocaleString()}
        </span>
        <span className="widget-secondary">pending</span>
        <span className="widget-secondary ml-auto shrink-0 text-xs tabular-nums">
          {payload.processing.toLocaleString()} processing
        </span>
      </div>
      {recent.length > 0 ? (
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {recent.map((item) => (
            <WidgetRow
              key={item.id}
              dotClassName={statusDotClassName(item.status)}
              label={item.title}
              value={item.requested_by ? `${item.requested_by} · ${item.status}` : item.status}
            />
          ))}
        </div>
      ) : (
        <div className="widget-secondary py-1">No recent requests</div>
      )}
      <WidgetFooter
        left={`${payload.available.toLocaleString()} available`}
        right={`${payload.total.toLocaleString()} total`}
      />
    </div>
  );
}
