import { useEffect, useRef } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { buffer } from "../../app/store.ts";
import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import css from "./live.module.css";
import { formatNumber } from "./format.ts";

/** Apart from the status colours on purpose: a line colour means "which signal", never "how is it". */
export const LINES = ["#7cb7ff", "#e8d28a", "#b9a3ff", "#7fd8d4", "#f0a6ca", "#c9c4bd", "#b4d68c", "#ffb59a"];

/** What all charts show. `end: null` follows the newest data. Times are backend milliseconds. */
export interface TimeView {
  windowMs: number;
  end: number | null;
  zoom: [number, number] | null;
}

interface Line {
  signal: SignalSummary;
  ch: number;
}

const two = (n: number) => String(n).padStart(2, "0");
const clock = (s: number) => {
  const d = new Date(s * 1000);
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
};

/** Charts take turns, so that drawing many of them never holds up a frame for long. */
const waiting = new Set<() => void>();
let frame = 0;
const DRAW_MS = 5;

function takeTurns(): void {
  const start = performance.now();
  for (const draw of waiting) {
    waiting.delete(draw);
    draw();
    if (performance.now() - start >= DRAW_MS) break;
  }
  frame = waiting.size > 0 ? requestAnimationFrame(takeTurns) : 0;
}

function plan(draw: () => void): void {
  // Several batches or changes before its turn are drawn once.
  waiting.add(draw);
  frame ||= requestAnimationFrame(takeTurns);
}

/** One chart for signals with the same unit. */
export function Chart(p: { lines: Line[]; view: TimeView; height: number; onZoom?: (range: [number, number]) => void }) {
  const host = useRef<HTMLDivElement>(null);
  const values = useRef<(HTMLElement | null)[]>([]);
  const props = useRef(p);
  props.current = p;
  const redraw = useRef<() => void>(() => {});
  const key = p.lines.map((l) => `${l.ch} ${l.signal.uid}`).join();

  useEffect(() => {
    const box = host.current!;
    const { lines } = props.current;
    const showValues = (u: uPlot) => {
      const i = u.cursor.idx;
      lines.forEach((l, k) => {
        const node = values.current[k];
        if (!node) return;
        const w = buffer.view(l.ch);
        const at = i == null ? w.last?.v : nearest(u.data[k + 1]!, i);
        node.textContent = at == null ? "No data" : formatNumber(at, w.decimals);
      });
    };
    const u = new uPlot(
      {
        width: Math.max(box.clientWidth, 100),
        height: props.current.height,
        pxAlign: false,
        legend: { show: false },
        cursor: { sync: { key: "live", setSeries: false }, drag: { x: true, y: false, setScale: false }, points: { size: 7 } },
        scales: { x: { time: true }, y: { range: (_u, lo, hi) => padded(lo, hi) } },
        axes: [
          { stroke: "#b8b4af", grid: { stroke: "#ffffff14", width: 1 }, ticks: { show: false }, font: "12px Manrope Variable", size: 30, space: 90, values: (_u, s) => s.map(clock) },
          { stroke: "#b8b4af", grid: { stroke: "#ffffff14", width: 1 }, ticks: { show: false }, font: "12px Manrope Variable", size: 64, space: 32, values: (_u, v) => v.map((x) => formatNumber(x)) },
        ],
        series: [
          {},
          ...lines.map((l, k) => ({
            label: l.signal.name,
            stroke: LINES[k % LINES.length]!,
            width: 1.75,
            points: { show: false },
            ...(l.signal.kind === "number" ? {} : { paths: uPlot.paths.stepped!({ align: 1 }) }),
          })),
        ],
        hooks: {
          setCursor: [showValues],
          setSelect: [
            (self) => {
              if (self.select.width < 5) return;
              const at = (x: number) => self.posToVal(x, "x") * 1000 - buffer.epoch;
              props.current.onZoom?.([at(self.select.left), at(self.select.left + self.select.width)]);
              self.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
            },
          ],
        },
      },
      empty(lines.length),
      box,
    );

    let drawn = 0;
    let pixel = 0;
    const draw = () => {
      const { view } = props.current;
      const end = view.zoom?.[1] ?? view.end ?? buffer.now();
      const start = view.zoom?.[0] ?? end - view.windowMs;
      drawn = performance.now();
      pixel = (end - start) / Math.max(u.bbox.width / devicePixelRatio, 1);
      u.batch(() => {
        u.setData(aligned(lines.map((l) => l.ch), start, end, pixel), false);
        u.setScale("x", { min: (start + buffer.epoch) / 1000, max: (end + buffer.epoch) / 1000 });
      });
      showValues(u);
    };
    const now = () => plan(draw);
    redraw.current = now;
    const stop = buffer.subscribeAll(() => {
      // A long window moves by less than a pixel between two batches. Then only the number changes.
      if (buffer.paused || performance.now() - drawn >= pixel) now();
      else showValues(u);
    });
    const size = new ResizeObserver(() => box.clientWidth > 0 && u.setSize({ width: box.clientWidth, height: props.current.height }));
    size.observe(box);
    now();
    return () => {
      stop();
      size.disconnect();
      waiting.delete(draw);
      u.destroy();
    };
  }, [key, p.height]);

  useEffect(() => redraw.current(), [p.view]);

  return (
    <figure className={css.chart}>
      <figcaption>
        {p.lines.map((l, k) => (
          <span key={l.signal.uid}>
            <i style={{ background: LINES[k % LINES.length] }} />
            {l.signal.name} <b ref={(n) => void (values.current[k] = n)} /> {l.signal.unit}
          </span>
        ))}
      </figcaption>
      <div ref={host} role="img" aria-label={`Graph of ${p.lines.map((l) => l.signal.name).join(", ")}`} />
    </figure>
  );
}

const empty = (n: number): uPlot.AlignedData => [[], ...Array.from({ length: n }, () => [])] as unknown as uPlot.AlignedData;

/**
 * At most the lowest and the highest sample of every `step` milliseconds, so that short peaks stay visible. Keeps failed
 * readings. The steps do not move with the window, so the line does not flicker.
 */
export function thin(t: number[], v: (number | null)[], step: number): { t: number[]; v: (number | null)[] } {
  if (t.length < 3 || (t.at(-1)! - t[0]!) / step > t.length) return { t, v };
  const out = { t: [] as number[], v: [] as (number | null)[] };
  const add = (i: number) => {
    out.t.push(t[i]!);
    out.v.push(v[i]!);
  };
  for (let i = 0; i < t.length; ) {
    if (v[i] === null) {
      add(i++);
      continue;
    }
    const group = Math.floor(t[i]! / step);
    let lo = i;
    let hi = i;
    for (i++; i < t.length && v[i] !== null && Math.floor(t[i]! / step) === group; i++) {
      if (v[i]! < v[lo]!) lo = i;
      if (v[i]! >= v[hi]!) hi = i;
    }
    add(Math.min(lo, hi));
    if (lo !== hi) add(Math.max(lo, hi));
  }
  return out;
}

/** All lines on one list of times. `undefined`: this line has no sample then. `null`: its reading failed, so a gap. */
export function aligned(channels: number[], start: number, end: number, pixel = 0): uPlot.AlignedData {
  const samples = (ch: number) => {
    const { t, v } = buffer.since(ch, start);
    return pixel > 0 ? thin(t, v, 2 * pixel) : { t, v };
  };
  const tables = channels.flatMap((ch): uPlot.AlignedData[] => {
    const { t, v } = samples(ch);
    let n = t.length;
    // One sample past the end lets the line leave the chart instead of stopping short of it.
    while (n > 1 && t[n - 2]! > end) n--;
    return n === 0 ? [] : [[t.slice(0, n).map((x) => (x + buffer.epoch) / 1000), v.slice(0, n)]];
  });
  if (tables.length < channels.length) {
    // A line without samples keeps its place, so that colours do not shift.
    const all = channels.map((ch): uPlot.AlignedData => {
      const { t, v } = samples(ch);
      return [t.length ? t.map((x) => (x + buffer.epoch) / 1000) : [(start + buffer.epoch) / 1000], t.length ? v : [null]];
    });
    return uPlot.join(all, all.map(() => [0, 2]));
  }
  // 2: a null stays a gap also where another line has a sample.
  return tables.length === 1 ? tables[0]! : uPlot.join(tables, tables.map(() => [0, 2]));
}

function nearest(v: ArrayLike<number | null | undefined>, i: number): number | null | undefined {
  for (let k = i; k >= 0; k--) if (v[k] !== undefined) return v[k];
  return undefined;
}

/** Room above and below. A constant value gets a line in the middle. */
function padded(lo: number | null, hi: number | null): [number, number] {
  if (lo === null || hi === null) return [0, 1];
  const room = (hi - lo) * 0.1 || Math.abs(hi) * 0.1 || 1;
  return [lo - room, hi + room];
}
