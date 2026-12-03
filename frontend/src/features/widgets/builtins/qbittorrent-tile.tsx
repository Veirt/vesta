import * as v from "valibot";
import { WidgetError, WidgetFooter, WidgetRow } from "@/features/widgets/builtins/shared";
import { QBittorrentPayloadSchema, type WidgetData } from "@/features/widgets/widget-schemas";
import { formatTransferRate, percentDisplay } from "@/shared/lib/format";

type QBittorrentTorrent = v.InferOutput<typeof QBittorrentPayloadSchema>["torrents"][number];

const STATE_DOT_CLASS: Record<QBittorrentTorrent["state"], string> = {
  downloading: "bg-sky-500",
  seeding: "bg-emerald-500",
  error: "bg-red-500",
  checking: "bg-amber-500",
  paused: "bg-zinc-500",
};

function formatTorrentValue(torrent: QBittorrentTorrent): string {
  if (torrent.state === "downloading") {
    return `${percentDisplay(torrent.progress_percent)} · ${formatTransferRate(torrent.download_speed)}`;
  }
  if (torrent.state === "seeding" && torrent.upload_speed > 0) {
    return `↑ ${formatTransferRate(torrent.upload_speed)}`;
  }
  return torrent.state;
}

export function QBittorrentTile({ data }: { data: WidgetData }) {
  const parsed = v.safeParse(QBittorrentPayloadSchema, data);
  if (!parsed.success) return <WidgetError message="Invalid qBittorrent payload." />;

  const payload = parsed.output;
  const torrents = payload.torrents.slice(0, 3);

  return (
    <div className="flex h-full min-h-0 flex-col gap-1">
      <div className="flex shrink-0 items-baseline gap-2">
        <span className="text-xl font-bold tabular-nums">
          ↓ {formatTransferRate(payload.download_speed)}
        </span>
        <span className="widget-secondary tabular-nums">
          ↑ {formatTransferRate(payload.upload_speed)}
        </span>
      </div>
      {torrents.length === 0 ? (
        <div className="widget-secondary py-1">No torrents</div>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {torrents.map((torrent) => (
            <WidgetRow
              key={torrent.hash}
              dotClassName={STATE_DOT_CLASS[torrent.state]}
              label={torrent.name}
              value={formatTorrentValue(torrent)}
            />
          ))}
        </div>
      )}
      <WidgetFooter
        left={`${payload.downloading_count} down · ${payload.seeding_count} seed`}
        right={`${payload.total_count} total`}
      />
    </div>
  );
}
