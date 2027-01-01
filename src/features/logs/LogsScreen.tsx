import { Trash2 } from "lucide-react";
import { useState } from "react";
import { useLoad } from "../../app/hooks.ts";
import { useApp, vehicleName } from "../../app/store.ts";
import { Button, Check, Dialog, Failed, Message, Segments } from "../../ui/index.tsx";
import { type AppError, api, toAppError } from "../live-data/api.ts";
import type { CsvLayout } from "../live-data/types/CsvLayout.ts";
import type { Exported } from "../live-data/types/Exported.ts";
import type { LogInfo } from "../live-data/types/LogInfo.ts";
import { formatDuration } from "../live/format.ts";
import css from "./logs.module.css";

const when = new Intl.DateTimeFormat("en-GB", { dateStyle: "medium", timeStyle: "short" });
const n = new Intl.NumberFormat("en");

export function LogsScreen() {
  const log = useApp((s) => s.log);
  const go = useApp((s) => s.go);
  const logs = useLoad(`logs ${log?.id}`, api.logList);
  const slugs = logs.state === "ready" ? [...new Set(logs.data.flatMap((l) => l.slug ?? []))] : [];
  const names = useLoad(slugs.join(), async () => new Map(await Promise.all(slugs.map(async (s) => [s, await vehicleName(s)] as const))));
  const title = (l: LogInfo) => {
    const name = l.slug === null ? "Standard OBD-II" : ((names.state === "ready" && names.data.get(l.slug)) || l.slug);
    return l.year ? `${name} ${l.year}` : name;
  };
  const [save, setSave] = useState<LogInfo | null>(null);
  const [remove, setRemove] = useState<LogInfo | null>(null);
  if (logs.state === "failed") return <Failed what="The logs could not be read" error={logs.error} again={logs.again} />;
  if (logs.state === "loading") return null;
  if (logs.data.length === 0) {
    return (
      <Message title="No logs yet" action={<Button primary onClick={() => go("live")}>Go to live values</Button>}>
        Connect, choose signals and press Log at the top. Every value is then saved on this Mac.
      </Message>
    );
  }
  return (
    <section className={css.logs}>
      <h1>Logs</h1>
      <p className={css.hint}>Saved on this Mac only. LKdiag never saves the vehicle identification number.</p>
      <ul>
        {logs.data.map((l) => {
          const running = l.id === log?.id;
          return (
            <li key={l.id}>
              <div>
                {title(l)}
                <small>
                  {when.format(new Date(l.startedAt))}
                  {l.endedAt && `, ${formatDuration(Date.parse(l.endedAt) - Date.parse(l.startedAt))}`}, {n.format(l.channels)} signals, {n.format(l.samples)} values
                </small>
                {l.adapter && <small>{l.adapter}</small>}
                {l.note && <small>{l.note}</small>}
              </div>
              {running ? <span>Running now</span> : (
                <>
                  <Button onClick={() => setSave(l)}>Save as CSV</Button>
                  <Button icon aria-label={`Delete the log of ${when.format(new Date(l.startedAt))}`} onClick={() => setRemove(l)}><Trash2 size={16} aria-hidden /></Button>
                </>
              )}
            </li>
          );
        })}
      </ul>
      {save && <ExportDialog log={save} onClose={() => setSave(null)} />}
      {remove && (
        <Dialog
          title="Delete this log?" onClose={() => setRemove(null)}
          actions={
            <>
              <Button onClick={() => setRemove(null)}>Keep it</Button>
              <Button primary onClick={() => void api.logDelete(remove.id).then(() => { setRemove(null); logs.again(); })}>Delete</Button>
            </>
          }
        >
          <p>{title(remove)}, {n.format(remove.samples)} values. This cannot be undone. CSV files that you saved stay.</p>
        </Dialog>
      )}
    </section>
  );
}

function ExportDialog({ log, onClose }: { log: LogInfo; onClose: () => void }) {
  const [layout, setLayout] = useState<CsvLayout>("long");
  const [fillForward, setFill] = useState(false);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Exported | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const save = () => {
    setBusy(true);
    setError(null);
    api.exportCsv(log.id, { layout, fillForward }).then(setDone, (e) => setError(toAppError(e))).finally(() => setBusy(false));
  };
  if (done) {
    return (
      <Dialog title="Saved" onClose={onClose} actions={<Button primary onClick={onClose}>Done</Button>}>
        <p>{n.format(done.rows)} rows. The JSON file beside it holds the definitions and the data credit.</p>
        <p className={css.path}>{done.csv}</p>
      </Dialog>
    );
  }
  return (
    <Dialog
      title="Save as CSV" onClose={onClose}
      actions={<><Button onClick={onClose}>Cancel</Button><Button primary disabled={busy} onClick={save}>{busy ? "Saving…" : "Save"}</Button></>}
    >
      <p>{layout === "long" ? "One row for every value, with its raw value, status and quality." : "One column for every signal. Good for a spreadsheet."}</p>
      <div>
        <Segments label="Layout" value={layout} onChange={setLayout} options={[["long", "Long"], ["wide", "Wide"]]} />
      </div>
      {layout === "wide" && (
        <div style={{ marginTop: 16 }}>
          <Check checked={fillForward} onChange={setFill} hint="Otherwise a cell is empty when there was no new reading.">Repeat the last value in empty cells</Check>
        </div>
      )}
      {error && <p role="alert">{error.message}</p>}
    </Dialog>
  );
}
