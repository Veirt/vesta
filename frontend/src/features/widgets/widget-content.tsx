import { BUILTIN_WIDGETS } from "@/features/widgets/builtins";
import { WidgetError } from "@/features/widgets/builtins/shared";
import { PluginWidgetContent } from "@/features/widgets/plugin-iframe";
import { PLUGIN_NAME_PREFIX, type WidgetData } from "@/features/widgets/widget-schemas";

export function WidgetContent({
  name,
  data,
  title,
}: {
  name: string;
  data: WidgetData;
  title?: string;
}) {
  if (name.startsWith(PLUGIN_NAME_PREFIX)) {
    return <PluginWidgetContent name={name} data={data} title={title} />;
  }
  const builtin = BUILTIN_WIDGETS[name];
  if (!builtin) {
    return <WidgetError message={`Unsupported widget: ${name}`} />;
  }
  const Tile = builtin.Component;
  return <Tile data={data} />;
}
