import { Pause, Play } from "lucide-react";
import { memo, useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { useChannel, useWide } from "../../app/hooks.ts";
import { type LiveTab, buffer, useApp } from "../../app/store.ts";
import { Bar, Button, Dialog, Message, Segments, Status } from "../../ui/index.tsx";
import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import type { ChannelView } from "./buffer.ts";
import { Chart, type TimeView } from "./Chart.tsx";
import { DetailCard } from "./DetailCard.tsx";
import { formatDuration, formatRate } from "./format.ts";
import { Gauge } from "./Gauge.tsx";
import css from "./live.module.css";
import { statusOf } from "./status.ts";
import { Trend } from "./Trend.tsx";
import { Value } from "./Value.tsx";

export function LiveBoard() {
  const { selected, current, setCurrent, tab, setTab, paused, togglePause, connection, go, connect, changed, setSearch } = useApp();
  const wide = useWide();
  const [sheet, setSheet] = useState(false);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const on = (e.target as HTMLElement).closest?.("button, input, select, textarea, summary, [role=dialog]");
      if (e.key !== " " || on) return;
      e.preventDefault();
      togglePause();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [togglePause]);
  const choose = useCallback((uid: string) => {
    setCurrent(uid);
    setSheet(true);
  }, [setCurrent]);

  if (selected.length === 0) {
    return (
      <Message title="No signals chosen" action={<Button primary onClick={() => go("signals")}>Choose signals</Button>}>
        Choose what you want to read. You can search by name, module or ID.
      </Message>
    );
  }
  const signal = selected.find((s) => s.uid === current) ?? selected[0]!;
  const on = connection.state === "on";
  return (
    <>
      {!on && (
        <Bar
          alert={connection.state === "lost"}
          action={connection.state !== "connecting" && (
            <>
              <Button onClick={() => go("start")}>Connect</Button>
              {connection.state === "off" && <Button onClick={() => void connect({ kind: "demo" })}>Use the demo vehicle</Button>}
            </>
          )}
        >
          {connection.state === "lost" ? `The connection was lost. ${connection.reason}` : connection.state === "connecting" ? "Connecting…" : "Not connected, so there are no live values yet."}
        </Bar>
      )}
      {changed.length > 0 && (
        <Bar action={<Button onClick={() => setSearch(changed[0]!.identifier)}>Find signals with the same request</Button>}>
          {changed.length === 1 ? "This definition changed" : `${changed.length} definitions changed`} in the catalogue: {changed.map((c) => c.name).join(", ")}.
        </Bar>
      )}
      {on && <Permission />}
      <div className={css.board}>
        <section className={css.work}>
          <div className={css.tools}>
            <Segments<LiveTab> label="View" value={tab} onChange={setTab} options={[["list", "List"], ["graphs", "Graphs"], ["gauges", "Gauges"]]} />
            <Button onClick={togglePause} aria-pressed={paused} disabled={!on && !paused}>
              {paused ? <Play size={15} aria-hidden /> : <Pause size={15} aria-hidden />}
              {paused ? "Go on" : "Pause"}
            </Button>
            <Rate paused={paused} />
          </div>
          {tab === "list" && <List rows={selected} current={signal.uid} choose={choose} />}
          {tab === "graphs" && <Graphs signals={selected} />}
          {tab === "gauges" && <div className={css.gauges}>{selected.map((s) => <Gauge key={s.uid} signal={s} />)}</div>}
        </section>
        {wide && <DetailCard key={signal.uid} signal={signal} />}
        {!wide && sheet && <div className={css.sheet}><DetailCard key={signal.uid} signal={signal} onClose={() => setSheet(false)} /></div>}
      </div>
    </>
  );
}

/** How fast the adapter really is. */
function Rate({ paused }: { paused: boolean }) {
  const stats = useSyncExternalStore(useCallback((f: () => void) => buffer.subscribeAll(f), []), () => buffer.stats);
  if (paused) return <p className={css.rate}>The screen is paused. Reading{useApp.getState().log ? " and the log go" : " goes"} on.</p>;
  if (!stats) return null;
  const slow = stats.stretch > 1.15 ? ` The adapter is at its limit, so values come ${stats.stretch.toFixed(1)} times less often than wanted.` : "";
  return <p className={css.rate}>{stats.requestsPerSecond.toFixed(0)} requests per second.{slow}</p>;
}

function List({ rows, current, choose }: { rows: SignalSummary[]; current: string; choose: (uid: string) => void }) {
  return (
    <ul className={css.list} aria-label="Live values">
      {rows.map((s) => <Row key={s.uid} signal={s} on={s.uid === current} choose={choose} />)}
    </ul>
  );
}

const Row = memo(function Row({ signal: s, on, choose }: { signal: SignalSummary; on: boolean; choose: (uid: string) => void }) {
  const w = useChannel(s.uid);
  const ch = useApp((a) => a.channels[s.uid]);
  const limits = useApp((a) => a.limits[s.uid]);
  return (
    <li>
      <button type="button" className={css.row} aria-pressed={on} onClick={() => choose(s.uid)}>
        <span className={css.name}>{s.name}<small>{s.module ?? s.sendId}</small></span>
        <Value signal={s} view={w} />
        <Trend ch={ch} width={120} height={32} />
        <Status {...statusOf({ state: w.state, status: s.status, quality: w.last?.q ?? null, value: w.last?.v ?? null, limits })} />
        <span className={css.hz}>{rateText(w)}</span>
      </button>
    </li>
  );
});

export function rateText(w: ChannelView): string {
  if (w.state !== "live") return "";
  return w.hz > 0 ? formatRate(w.hz) : w.count > 1 ? "No updates" : "Measuring";
}

const PER_CHART = 8;

/** Signals with the same unit share a chart. Without a unit, numbers cannot be compared, so each gets its own. */
export function chartGroups(signals: SignalSummary[]): SignalSummary[][] {
  const groups: SignalSummary[][] = [];
  for (const s of signals) {
    const g = s.unit !== null && s.kind === "number" ? groups.find((x) => x[0]!.unit === s.unit && x[0]!.kind === "number" && x.length < PER_CHART) : undefined;
    if (g) g.push(s);
    else groups.push([s]);
  }
  return groups;
}

const WINDOWS = [["30000", "30 s"], ["120000", "2 min"], ["600000", "10 min"]] as const;

function Graphs({ signals }: { signals: SignalSummary[] }) {
  const { channels, paused, togglePause } = useApp();
  const [view, setView] = useState<TimeView>({ windowMs: 120_000, end: null, zoom: null });
  const silent = useSilent(signals);
  const groups = useMemo(() => chartGroups(signals.filter((s) => !silent.includes(s))), [signals, silent]);
  useEffect(() => {
    if (!paused) setView((v) => ({ ...v, end: null, zoom: null }));
  }, [paused]);
  const zoom = useCallback((range: [number, number]) => {
    if (!useApp.getState().paused) togglePause();
    setView((v) => ({ ...v, zoom: range }));
  }, [togglePause]);
  const now = buffer.now();
  const first = Math.min(buffer.oldest() + view.windowMs, now);
  return (
    <div className={css.graphs}>
      <div className={css.tools}>
        <Segments label="Time window" value={String(view.windowMs) as "30000"} options={WINDOWS} onChange={(w) => setView((v) => ({ ...v, windowMs: Number(w), zoom: null }))} />
        {paused && !view.zoom && first < now && (
          <label className={css.back}>
            Back
            <input type="range" min={first} max={now} step={500} value={view.end ?? now} onChange={(e) => setView((v) => ({ ...v, end: Number(e.target.value) }))} />
            {formatDuration(now - (view.end ?? now))}
          </label>
        )}
        {view.zoom && <Button onClick={() => setView((v) => ({ ...v, zoom: null }))}>Leave zoom</Button>}
        <p className={css.rate}>{view.zoom ? "" : "Drag over a graph to zoom in."}</p>
      </div>
      {silent.length > 0 && <p className={`${css.rate} ${css.silent}`}>Without values, so not shown: {silent.map((s) => s.name).join(", ")}.</p>}
      {groups.map((g) => {
        const lines = g.flatMap((s) => (channels[s.uid] === undefined ? [] : [{ signal: s, ch: channels[s.uid]! }]));
        return lines.length > 0 && <Chart key={g[0]!.uid} lines={lines} view={view} height={groups.length === 1 ? 420 : 200} onZoom={zoom} />;
      })}
    </div>
  );
}

/** Signals that will not get a value on this connection. */
function useSilent(signals: SignalSummary[]): SignalSummary[] {
  const text = useSyncExternalStore(useCallback((f: () => void) => buffer.subscribeAll(f), []), () => {
    const { channels } = useApp.getState();
    const never = ["not_supported", "locked", "unavailable", "needs_session"];
    return signals.filter((s) => never.includes(buffer.view(channels[s.uid]).state)).map((s) => s.uid).join(" ");
  });
  return useMemo(() => signals.filter((s) => text.split(" ").includes(s.uid)), [signals, text]);
}

/** Asks once per connection before a module is put into another session. */
function Permission() {
  const { selected, sessions, allow } = useApp();
  const [ask, setAsk] = useState(false);
  const extended = selected.filter((s) => s.session === "03").length;
  const maker = selected.filter((s) => s.session === "C0" || s.session === "92").length;
  const count = (n: number) => `${n} ${n === 1 ? "signal needs" : "signals need"}`;
  return (
    <>
      {extended > 0 && !sessions.extended && (
        <Bar action={<Button onClick={() => setAsk(true)}>Allow…</Button>}>{count(extended)} an extended diagnostic session.</Bar>
      )}
      {maker > 0 && !sessions.advanced && (
        <Bar>{count(maker)} a manufacturer session. You can allow it in Settings under Advanced.</Bar>
      )}
      {ask && (
        <Dialog
          title="Allow extended diagnostic sessions?" onClose={() => setAsk(false)}
          actions={
            <>
              <Button onClick={() => setAsk(false)}>Not now</Button>
              <Button primary onClick={() => { setAsk(false); void allow({ ...sessions, extended: true }); }}>Allow for this connection</Button>
            </>
          }
        >
          <p>Some modules give these values only in this session. LKdiag still only reads, and ends the session when you disconnect.</p>
          <p>Do this with the car standing still. Some modules may pause normal functions during such a session.</p>
        </Dialog>
      )}
    </>
  );
}
