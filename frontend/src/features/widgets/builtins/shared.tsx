import type { ReactNode } from "react";

export function WidgetError({ message }: { message: string }) {
  return (
    <div className="widget-error" role="alert">
      {message}
    </div>
  );
}

export function WidgetEmpty({ message }: { message: string }) {
  return <div className="grid min-h-full place-items-center text-xl font-bold">{message}</div>;
}

export function WidgetFooter({ left, right }: { left: ReactNode; right?: ReactNode }) {
  return (
    <div className="widget-divider mt-auto flex shrink-0 items-center justify-between gap-2 pt-1 text-xs">
      <span className="truncate">{left}</span>
      {right !== undefined && (
        <span className="widget-secondary shrink-0 whitespace-nowrap tabular-nums">{right}</span>
      )}
    </div>
  );
}

export function WidgetRow({
  label,
  value,
  dotClassName,
  labelClassName,
  valueClassName,
}: {
  label: ReactNode;
  value: ReactNode;
  dotClassName?: string;
  labelClassName?: string;
  valueClassName?: string;
}) {
  return (
    <div className="flex items-center justify-between gap-2 py-px text-xs leading-5">
      <span className="flex min-w-0 items-center gap-1.5">
        {dotClassName && (
          <span className={`inline-block h-2 w-2 shrink-0 rounded-full ${dotClassName}`} />
        )}
        <span className={`truncate ${labelClassName ?? ""}`}>{label}</span>
      </span>
      <span
        className={`widget-secondary shrink-0 whitespace-nowrap tabular-nums ${valueClassName ?? ""}`}
      >
        {value}
      </span>
    </div>
  );
}

export function StatRow({
  label,
  percent,
  value,
}: {
  label: string;
  percent: number;
  value: string;
}) {
  return (
    <div className="widget-stat">
      <div className="widget-stat-heading">
        <span>{label}</span>
        <span className="widget-value">{value}</span>
      </div>
      <div className="widget-meter">
        <div
          className="widget-meter-fill"
          style={{ width: `${Math.max(0, Math.min(100, percent))}%` }}
        />
      </div>
    </div>
  );
}
