import * as v from "valibot";
import {
  WidgetEmpty,
  WidgetError,
  WidgetFooter,
  WidgetRow,
} from "@/features/widgets/builtins/shared";
import { ProwlarrPayloadSchema, type WidgetData } from "@/features/widgets/widget-schemas";

export function ProwlarrTile({ data }: { data: WidgetData }) {
  const parsed = v.safeParse(ProwlarrPayloadSchema, data);
  if (!parsed.success) return <WidgetError message="Invalid Prowlarr payload." />;

  const { indexers, totals } = parsed.output;
  const totalResponseTime = totals.average_response_time ?? null;

  return indexers.length === 0 ? (
    <WidgetEmpty message="No indexers" />
  ) : (
    <div className="flex h-full flex-col">
      <div className="flex flex-col justify-around">
        {indexers.map((indexer) => (
          <WidgetRow
            key={indexer.name}
            label={indexer.name}
            dotClassName={
              indexer.failed_queries > 0
                ? "bg-red-500"
                : indexer.enable
                  ? "bg-emerald-500"
                  : "bg-zinc-500"
            }
            labelClassName={indexer.failed_queries > 0 || indexer.enable ? "" : "text-zinc-500"}
            valueClassName={indexer.failed_queries > 0 ? "text-red-500" : ""}
            value={
              indexer.failed_queries > 0
                ? `${indexer.queries}q · ${indexer.failed_queries} failed`
                : `${indexer.queries}q · ${indexer.grabs}g`
            }
          />
        ))}
      </div>
      <WidgetFooter
        left={`${totals.queries}q · ${totals.grabs}g`}
        right={
          totalResponseTime !== null && totalResponseTime !== undefined
            ? `${Math.round(totalResponseTime)} ms`
            : "—"
        }
      />
    </div>
  );
}
