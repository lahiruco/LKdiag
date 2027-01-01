import { memo } from "react";
import { useChannel, useLoad } from "../../app/hooks.ts";
import { useApp } from "../../app/store.ts";
import { Status } from "../../ui/index.tsx";
import { api } from "../live-data/api.ts";
import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import { formatNumber } from "./format.ts";
import css from "./live.module.css";
import { type Scale, gaugeScale } from "./scale.ts";
import { statusOf } from "./status.ts";
import { Value } from "./Value.tsx";

const SWEEP = 240;
const R = 78;

function point(deg: number, r = R): string {
  const a = ((deg - 90) * Math.PI) / 180;
  return `${(100 + r * Math.cos(a)).toFixed(2)} ${(96 + r * Math.sin(a)).toFixed(2)}`;
}

function arc(from: number, to: number): string {
  return `M ${point(from)} A ${R} ${R} 0 ${to - from > 180 ? 1 : 0} 1 ${point(to)}`;
}

const SOURCE: Record<Scale["source"], string> = { limits: "Your limits", declared: "Declared range", auto: "Auto: range seen" };

export const Gauge = memo(function Gauge({ signal: s }: { signal: SignalSummary }) {
  const w = useChannel(s.uid);
  const { current, setCurrent, limits } = useApp();
  const own = limits[s.uid];
  const detail = useLoad(`signal ${s.uid}`, () => api.getSignal(s.uid));
  const declared = detail.state === "ready" ? detail.data : { declaredMin: null, declaredMax: null };
  const status = statusOf({ state: w.state, status: s.status, quality: w.last?.q ?? null, value: w.last?.v ?? null, limits: own });
  const scale = s.kind === "number" ? gaugeScale({ ...declared, unit: s.unit }, w, own) : null;
  const at = (v: number) => -SWEEP / 2 + (Math.min(Math.max((v - scale!.min) / (scale!.max - scale!.min), 0), 1)) * SWEEP;
  const v = w.state === "live" ? (w.last?.v ?? null) : null;
  return (
    <button type="button" className={css.gauge} aria-pressed={current === s.uid} onClick={() => setCurrent(s.uid)}>
      <span className={css.gaugeName} title={s.name}>{s.name}</span>
      <svg viewBox="0 0 200 156" aria-hidden>
        <path d={arc(-SWEEP / 2, SWEEP / 2)} className={css.track} />
        {scale && v !== null && at(v) > -SWEEP / 2 + 0.5 && <path d={arc(-SWEEP / 2, at(v))} className={css.fill} />}
        {scale && own?.low != null && <path d={arc(-SWEEP / 2, at(own.low))} className={css.zone} />}
        {scale && own?.high != null && <path d={arc(at(own.high), SWEEP / 2)} className={css.zone} />}
        {scale && (
          <>
            <text x="32" y="154" textAnchor="middle">{formatNumber(scale.min)}</text>
            <text x="168" y="154" textAnchor="middle">{formatNumber(scale.max)}</text>
          </>
        )}
      </svg>
      <span className={css.gaugeValue}><Value signal={s} view={w} big /></span>
      <span className={css.gaugeFoot}>
        <Status {...status} />
        <small>{scale ? SOURCE[scale.source] : ""}</small>
      </span>
    </button>
  );
});
