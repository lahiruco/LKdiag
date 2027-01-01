import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { useChannel, useLoad } from "../../app/hooks.ts";
import { useApp } from "../../app/store.ts";
import { Button, Failed, Segments, Status } from "../../ui/index.tsx";
import ui from "../../ui/ui.module.css";
import { api } from "../live-data/api.ts";
import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import { attention } from "./attention.ts";
import { Chart } from "./Chart.tsx";
import { formatNumber, requestText } from "./format.ts";
import { rateText } from "./LiveBoard.tsx";
import css from "./live.module.css";
import { STATUS_TEXT, statusOf } from "./status.ts";
import { Trend } from "./Trend.tsx";
import { Value } from "./Value.tsx";

type Tab = "value" | "graph" | "definition";

export function DetailCard({ signal: s, onClose }: { signal: SignalSummary; onClose?: (() => void) | undefined }) {
  const w = useChannel(s.uid);
  const [tab, setTab] = useState<Tab>("value");
  const { limits, toggle, channels } = useApp();
  const own = limits[s.uid];
  const note = attention(s, w, own);
  return (
    <aside className={css.card} aria-label={`Details of ${s.name}`}>
      <header>
        <h2>{s.name}</h2>
        {onClose && <Button icon aria-label="Close details" onClick={onClose}><X size={18} aria-hidden /></Button>}
      </header>
      <Status {...statusOf({ state: w.state, status: s.status, quality: w.last?.q ?? null, value: w.last?.v ?? null, limits: own })} />
      <Value signal={s} view={w} big />
      {note && <p className={note.alert ? css.alert : css.note}>{note.text}</p>}
      <Segments label="Details" value={tab} onChange={setTab} options={[["value", "Value"], ["graph", "Graph"], ["definition", "Definition"]]} />
      {tab === "value" && (
        <>
          <div className={css.cardTrend}><Trend ch={channels[s.uid]} width={290} height={56} /></div>
          <dl className={css.facts}>
            <Fact name="Raw value">{w.last?.raw ?? "–"}</Fact>
            <Fact name="Minimum">{w.min === null ? "–" : formatNumber(w.min, w.decimals)}</Fact>
            <Fact name="Maximum">{w.max === null ? "–" : formatNumber(w.max, w.decimals)}</Fact>
            <Fact name="Average">{w.count === 0 || s.kind !== "number" ? "–" : formatNumber(w.sum / w.count, w.decimals)}</Fact>
            <Fact name="Updates">{rateText(w) || "–"}</Fact>
            <Fact name="Module">{s.module ?? "Not named"}</Fact>
            <Fact name="Request">{requestText(s)}</Fact>
            <Fact name="Answered by">{w.replyId ?? "–"}</Fact>
          </dl>
          {s.kind === "number" && <LimitEditor key={s.uid} signal={s} />}
          <Button onClick={() => toggle(s)}>Remove from live values</Button>
        </>
      )}
      {tab === "graph" && (channels[s.uid] === undefined
        ? <p className={css.note}>Connect to see a graph.</p>
        : <Chart lines={[{ signal: s, ch: channels[s.uid]! }]} view={TWO_MINUTES} height={260} />)}
      {tab === "definition" && <Definition signal={s} />}
    </aside>
  );
}

const TWO_MINUTES = { windowMs: 120_000, end: null, zoom: null };

function Fact({ name, children }: { name: string; children: React.ReactNode }) {
  return <div><dt>{name}</dt><dd>{children}</dd></div>;
}

/** Limits are always the user's own. LKdiag never suggests any. */
function LimitEditor({ signal: s }: { signal: SignalSummary }) {
  const { limits, setLimits } = useApp();
  const text = (v: number | null | undefined) => (v == null ? "" : String(v));
  const [low, setLow] = useState(text(limits[s.uid]?.low));
  const [high, setHigh] = useState(text(limits[s.uid]?.high));
  const number = (t: string) => (t.trim() === "" ? null : Number(t.replace(",", ".")));
  const [lo, hi] = [number(low), number(high)];
  const wrong = Number.isNaN(lo) || Number.isNaN(hi) ? "Enter a number." : lo !== null && hi !== null && lo >= hi ? "The lower limit must be below the upper one." : null;
  useEffect(() => {
    if (!wrong) setLimits(s.uid, lo === null && hi === null ? null : { low: lo, high: hi });
  }, [lo, hi, wrong]);
  return (
    <fieldset className={css.limits}>
      <legend>Your limits{s.unit ? `, ${s.unit}` : ""}</legend>
      <input className={ui.field} inputMode="decimal" aria-label="Lower limit" placeholder="Lower" value={low} onChange={(e) => setLow(e.target.value)} />
      <input className={ui.field} inputMode="decimal" aria-label="Upper limit" placeholder="Upper" value={high} onChange={(e) => setHigh(e.target.value)} />
      {wrong && <p role="alert">{wrong}</p>}
    </fieldset>
  );
}

function Definition({ signal: s }: { signal: SignalSummary }) {
  const d = useLoad(`signal ${s.uid}`, () => api.getSignal(s.uid));
  if (d.state === "failed") return <Failed what="The definition could not be read" error={d.error} again={d.again} />;
  if (d.state === "loading") return null;
  const x = d.data;
  return (
    <>
      <dl className={css.facts}>
        <Fact name="Status">{STATUS_TEXT[s.status]}</Fact>
        {s.status !== "standard" && s.confirmedYears && <Fact name="Confirmed years">{s.confirmedYears.replace("years not stated", "Not stated")}</Fact>}
        <Fact name="Request">{requestText(s)}</Fact>
        <Fact name="Reply ID">{s.replyId ?? "Not in the source"}</Fact>
        {s.session && s.session !== "01" && <Fact name="Session">{s.session}</Fact>}
        <Fact name="Formula">{x.sourceFormula}</Fact>
        <Fact name="Unit">{x.unit ?? (x.unitKnown ? "None" : "Unknown")}</Fact>
        <Fact name="Can store">{x.declaredMin === null || x.declaredMax === null ? "Not declared" : `${formatNumber(x.declaredMin)} to ${formatNumber(x.declaredMax)}`}</Fact>
      </dl>
      {x.correction && (
        <div className={css.note}>
          <p>Corrected by the catalogue: {x.correction.formula}</p>
          <p>{x.correction.reason}</p>
        </div>
      )}
      {x.description && <p className={css.note}>{x.description}</p>}
      {x.labels.length > 0 && (
        <details className={css.labels}>
          <summary>{x.labels.length} text labels</summary>
          <dl className={css.facts}>{x.labels.map((l) => <Fact key={l.raw} name={String(l.raw)}>{l.label}</Fact>)}</dl>
        </details>
      )}
      {s.flags.map((f) => <p key={f.rule + f.detail} className={css.note}>{f.detail}</p>)}
      {x.sourceUrl && <p className={css.source}>Source: {x.sourceUrl}</p>}
    </>
  );
}
