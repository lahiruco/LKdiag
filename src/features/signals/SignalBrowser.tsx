import { useVirtualizer } from "@tanstack/react-virtual";
import { Trash2 } from "lucide-react";
import { memo, useDeferredValue, useMemo, useRef, useState } from "react";
import { useLoad } from "../../app/hooks.ts";
import { useApp, vehicleQuery } from "../../app/store.ts";
import { Button, Check, Dialog, Failed, Message, Status } from "../../ui/index.tsx";
import ui from "../../ui/ui.module.css";
import { api } from "../live-data/api.ts";
import type { SignalQuery } from "../live-data/types/SignalQuery.ts";
import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import type { Watchlist } from "../live-data/types/Watchlist.ts";
import { STATUS_TEXT } from "../live/status.ts";
import css from "./browser.module.css";

const PAGE = 500;
const ROW = 48;

/** All rows of a query. The largest list needs three pages. */
async function loadAll(q: SignalQuery): Promise<SignalSummary[]> {
  const first = await api.listSignals({ ...q, offset: 0, limit: PAGE });
  const rest = [];
  for (let offset = PAGE; offset < first.total; offset += PAGE) rest.push(api.listSignals({ ...q, offset, limit: PAGE }));
  const all = [first, ...(await Promise.all(rest))].flatMap((p) => p.items);
  // The search also looks in descriptions. Signals that carry the words in their name come first.
  const words = (q.query ?? "").toLowerCase().split(/\s+/).filter(Boolean);
  const named = (s: SignalSummary) => words.every((w) => s.name.toLowerCase().includes(w));
  return words.length === 0 ? all : [...all.filter(named), ...all.filter((s) => !named(s))];
}

const BLOCKED = {
  definition_error: "The definition has an error, so LKdiag does not read it.",
  transport: "This module uses K-line, which LKdiag does not support yet.",
} as const;

export function SignalBrowser() {
  const { vehicle, selected, toggle, search, setSearch, go, clearSelection } = useApp();
  const [category, setCategory] = useState<string | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const text = useDeferredValue(search);
  const query: SignalQuery = {
    ...vehicleQuery(vehicle),
    ...(text.trim() ? { query: text } : {}),
    ...(confirmed ? { status: "confirmed" } : {}),
  };
  const key = JSON.stringify(query);
  const categories = useLoad(key, () => api.listCategories(query));
  // A category that the new filter empties must not hide everything.
  const shown = categories.state === "ready" && !categories.data.some((c) => c.category === category) ? null : category;
  const rows = useLoad(`${key} ${shown}`, () => loadAll({ ...query, ...(shown ? { category: shown } : {}) }));
  const suggested = useLoad(JSON.stringify(vehicleQuery(vehicle)), async () => {
    const all = await loadAll(vehicleQuery(vehicle));
    const metrics = new Set<string>();
    return all.filter((s) => s.suggestedMetric && !s.blocked && !metrics.has(s.suggestedMetric) && metrics.add(s.suggestedMetric)).slice(0, 12);
  });
  const chosen = useMemo(() => new Set(selected.map((s) => s.uid)), [selected]);

  if (!vehicle) {
    return (
      <Message title="Choose a vehicle first" action={<Button primary onClick={() => go("start")}>Choose a vehicle</Button>}>
        The signals depend on the make, the model and the year.
      </Message>
    );
  }
  return (
    <div className={css.browser}>
      <aside className={css.side}>
        <Check checked={confirmed} onChange={setConfirmed} hint="Seen working on this model">Confirmed only</Check>
        <h2>System</h2>
        <ul>
          <li>
            <button type="button" aria-pressed={shown === null} onClick={() => setCategory(null)}>
              All <small>{categories.state === "ready" ? categories.data.reduce((n, c) => n + c.signals, 0) : ""}</small>
            </button>
          </li>
          {categories.state === "ready" && categories.data.map((c) => (
            <li key={c.category}>
              <button type="button" aria-pressed={c.category === shown} onClick={() => setCategory(c.category)}>
                {c.category === "DTCs" ? "Trouble code counts" : c.category} <small>{c.signals}</small>
              </button>
            </li>
          ))}
        </ul>
        <SavedLists />
      </aside>
      <div className={css.content}>
        {suggested.state === "ready" && suggested.data.length > 0 && !text && !shown && (
          <div className={css.suggested} role="group" aria-label="Suggested signals">
            {suggested.data.map((s) => (
              <Button key={s.uid} aria-pressed={chosen.has(s.uid)} onClick={() => toggle(s)}>{s.name}</Button>
            ))}
          </div>
        )}
        <div className={css.head} aria-hidden>
          <span /><span>Signal</span><span>Module and request</span><span>Unit</span><span>Status</span>
        </div>
        {rows.state === "failed" && <Failed what="The signals could not be read" error={rows.error} again={rows.again} />}
        {rows.state === "ready" && rows.data.length === 0 && (
          <Message title="No signal found" action={<Button onClick={() => { setSearch(""); setConfirmed(false); setCategory(null); }}>Show all signals</Button>}>
            Nothing matches the search and filters.
          </Message>
        )}
        {rows.state === "ready" && rows.data.length > 0 && <Rows key={`${key} ${shown}`} rows={rows.data} chosen={chosen} toggle={toggle} />}
        {rows.state === "loading" && <div className={css.scroll} aria-busy="true" />}
        <footer className={css.foot}>
          <p role="status">{selected.length === 0 ? "No signals chosen" : `${selected.length} chosen`}</p>
          {selected.length > 0 && <Button onClick={clearSelection}>Clear</Button>}
          <Button primary disabled={selected.length === 0} onClick={() => go("live")}>Show live values</Button>
        </footer>
      </div>
    </div>
  );
}

function Rows({ rows, chosen, toggle }: { rows: SignalSummary[]; chosen: Set<string>; toggle: (s: SignalSummary) => void }) {
  const scroll = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => scroll.current, estimateSize: () => ROW, overscan: 12 });
  return (
    <div ref={scroll} className={css.scroll}>
      <div className={css.inner} style={{ height: v.getTotalSize() }}>
        {v.getVirtualItems().map((i) => (
          <SignalRow key={rows[i.index]!.uid} signal={rows[i.index]!} top={i.start} on={chosen.has(rows[i.index]!.uid)} toggle={toggle} />
        ))}
      </div>
    </div>
  );
}

const SignalRow = memo(function SignalRow({ signal: s, top, on, toggle }: { signal: SignalSummary; top: number; on: boolean; toggle: (s: SignalSummary) => void }) {
  const why = s.blocked ? BLOCKED[s.blocked] : undefined;
  return (
    <label className={`${css.row} ${why ? css.off : ""}`} style={{ transform: `translateY(${top}px)` }} title={why}>
      <input type="checkbox" checked={on} disabled={!!why} onChange={() => toggle(s)} />
      <span title={s.name}>{s.name}</span>
      <span className={css.dim}>{s.module ? `${s.module}, ` : ""}{s.sendId} {s.service} {s.identifier}</span>
      <span className={css.dim}>{s.unit ?? (s.unitKnown ? "" : "Unknown")}</span>
      {why ? <Status tone="idle" word="Not readable" /> : <Status tone={s.status === "unconfirmed" ? "warn" : "ok"} word={STATUS_TEXT[s.status]} />}
    </label>
  );
});

function SavedLists() {
  const { selected, limits, vehicle, openWatchlist } = useApp();
  const lists = useLoad("watchlists", api.watchlists);
  const [name, setName] = useState<string | null>(null);
  const [remove, setRemove] = useState<Watchlist | null>(null);
  const mine = lists.state === "ready" ? lists.data.filter((l) => l.slug === (vehicle?.slug ?? null)) : [];
  if (mine.length === 0 && selected.length === 0) return null;
  const save = async () => {
    const items = selected.map((s) => ({
      uid: s.uid, name: s.name, identifier: s.identifier, widget: "row", low: limits[s.uid]?.low ?? null, high: limits[s.uid]?.high ?? null,
    }));
    const same = mine.find((l) => l.name === name!.trim());
    await api.saveWatchlist(same?.id ?? null, name!.trim(), vehicle?.slug ?? null, items);
    setName(null);
    lists.again();
  };
  return (
    <>
      <h2>Saved lists</h2>
      <ul>
        {mine.map((l) => (
          <li key={l.id} className={css.saved}>
            <button type="button" onClick={() => void openWatchlist(l)}>{l.name} <small>{l.items.length}</small></button>
            <button type="button" aria-label={`Delete ${l.name}`} onClick={() => setRemove(l)}><Trash2 size={15} aria-hidden /></button>
          </li>
        ))}
      </ul>
      {selected.length > 0 && <Button onClick={() => setName("")}>Save this choice</Button>}
      {name !== null && (
        <Dialog
          title="Save this choice" onClose={() => setName(null)}
          actions={<><Button onClick={() => setName(null)}>Cancel</Button><Button primary disabled={!name.trim()} onClick={() => void save()}>Save</Button></>}
        >
          <p>{selected.length} signals and their limits. A list with the same name is replaced.</p>
          <input className={ui.field} aria-label="Name of the list" placeholder="Name" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void save()} />
        </Dialog>
      )}
      {remove && (
        <Dialog
          title={`Delete ${remove.name}?`} onClose={() => setRemove(null)}
          actions={<><Button onClick={() => setRemove(null)}>Keep it</Button><Button primary onClick={() => void api.deleteWatchlist(remove.id).then(() => { setRemove(null); lists.again(); })}>Delete</Button></>}
        >
          <p>The list is removed from LKdiag. Logs stay.</p>
        </Dialog>
      )}
    </>
  );
}
