import type { ReactNode } from "react";
import type { DashboardWidget } from "@/shared/schemas/core";
import { BUILTIN_WIDGETS } from "@/features/widgets/builtins";
import { WidgetError } from "@/features/widgets/builtins/shared";
import { useWidgetData } from "@/features/widgets/use-widget-data";
import { WidgetContent } from "@/features/widgets/widget-content";
import { WidgetPreviewBody } from "@/features/widgets/widget-preview";
import { layoutStyle } from "@/features/widgets/widget-schemas";

function WidgetFrame({
  widget,
  editing,
  children,
}: {
  widget: DashboardWidget;
  editing: boolean;
  children: ReactNode;
}) {
  const showTitle = !BUILTIN_WIDGETS[widget.name]?.hideFrameTitle;
  return (
    <article
      className={`widget-frame${editing ? " h-full" : " service-layout-item"}`}
      style={editing ? undefined : layoutStyle(widget)}
      aria-label={`${widget.title} widget`}
    >
      {showTitle && <h3 className="widget-card-title">{widget.title}</h3>}
      <div className="widget-card-content">{children}</div>
    </article>
  );
}

function LiveWidgetCard({ widget }: { widget: DashboardWidget }) {
  const state = useWidgetData(widget.name, widget.id, widget.refresh_interval_secs);
  return (
    <WidgetFrame widget={widget} editing={false}>
      {state.status === "error" ? (
        <WidgetError message={state.error} />
      ) : state.status === "loading" ? (
        <div className="widget-loading">Loading…</div>
      ) : (
        <WidgetContent name={widget.name} data={state.data} title={widget.title} />
      )}
    </WidgetFrame>
  );
}

export function WidgetCard({
  widget,
  editing = false,
}: {
  widget: DashboardWidget;
  editing?: boolean;
}) {
  if (editing) {
    return (
      <WidgetFrame widget={widget} editing>
        <WidgetPreviewBody name={widget.name} title={widget.title} />
      </WidgetFrame>
    );
  }
  return <LiveWidgetCard widget={widget} />;
}
