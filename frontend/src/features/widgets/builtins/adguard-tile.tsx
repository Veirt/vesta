import * as v from "valibot";
import { WidgetError, WidgetFooter, WidgetRow } from "@/features/widgets/builtins/shared";
import { AdGuardPayloadSchema, type WidgetData } from "@/features/widgets/widget-schemas";
import { percentDisplay } from "@/shared/lib/format";

export function AdGuardTile({ data }: { data: WidgetData }) {
  const parsed = v.safeParse(AdGuardPayloadSchema, data);
  if (!parsed.success) return <WidgetError message="Invalid AdGuard Home payload." />;

  const payload = parsed.output;
  const topDomains = payload.top_blocked_domains.slice(0, 3);

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-baseline gap-2">
        <span className="text-2xl font-bold tabular-nums">
          {payload.num_dns_queries.toLocaleString()}
        </span>
        <span className="widget-secondary">DNS queries</span>
      </div>
      <div className="tabular-nums">
        {payload.num_blocked_filtering.toLocaleString()} blocked ·{" "}
        {percentDisplay(payload.blocked_percent)}
      </div>
      {topDomains.length > 0 ? (
        <div className="flex flex-col justify-around">
          {topDomains.map((row) => (
            <WidgetRow key={row.domain} label={row.domain} value={row.count.toLocaleString()} />
          ))}
        </div>
      ) : null}
      <WidgetFooter
        left={
          <span
            className={
              payload.protection_enabled ? "text-emerald-600 dark:text-emerald-400" : "text-red-500"
            }
          >
            {payload.protection_enabled ? "Protected" : "Disabled"}
          </span>
        }
        right={`${
          payload.avg_processing_time !== null && payload.avg_processing_time !== undefined
            ? `${Math.round(payload.avg_processing_time * 1000)} ms`
            : "—"
        } · ${payload.rules_count} rules`}
      />
    </div>
  );
}
