import type { ChannelState } from "../live-data/types/ChannelState.ts";
import type { ChannelStatus } from "../live-data/types/ChannelStatus.ts";
import type { LiveBatch } from "../live-data/types/LiveBatch.ts";
import type { LiveStats } from "../live-data/types/LiveStats.ts";
import type { Sample } from "../live-data/types/Sample.ts";
import { decimalsFor } from "./format.ts";

/** Ten minutes, like the backend. */
export const HISTORY_MS = 600_000;

/** What a row or card shows of one channel. A new object for every change. */
export interface ChannelView {
  state: ChannelState;
  detail: string | null;
  replyId: string | null;
  last: Sample | null;
  hz: number;
  decimals: number;
  min: number | null;
  max: number | null;
  sum: number;
  count: number;
}

interface Channel {
  view: ChannelView;
  t: number[];
  /** `null` marks a gap. */
  v: (number | null)[];
  listeners: Set<() => void>;
}

const EMPTY: ChannelView = {
  state: "waiting", detail: null, replyId: null, last: null, hz: 0, decimals: 0, min: null, max: null, sum: 0, count: 0,
};

/** Live samples live outside React. Components subscribe to one channel each. */
export class LiveBuffer {
  private channels = new Map<number, Channel>();
  private tick = new Set<() => void>();
  stats: LiveStats | null = null;
  /** Backend time of the newest batch, and when it arrived here. */
  private clock = { t: 0, at: 0 };
  /** What the screen shows while paused. Reading and logging go on. */
  private frozen: { views: Map<number, ChannelView>; now: number } | null = null;
  /** Add this to a backend time to get the time of day. */
  epoch = 0;

  private channel(ch: number): Channel {
    let c = this.channels.get(ch);
    if (!c) {
      c = { view: EMPTY, t: [], v: [], listeners: new Set() };
      this.channels.set(ch, c);
    }
    return c;
  }

  push(b: LiveBatch): void {
    const changed = new Set<Channel>();
    for (const s of b.states) {
      this.setState(s);
      changed.add(this.channel(s.ch));
    }
    for (const s of b.samples) changed.add(this.add(s));
    for (const [ch, hz] of Object.entries(b.stats.channelHz)) {
      const c = this.channel(Number(ch));
      if (hz !== undefined && Math.abs(c.view.hz - hz) > 0.02 * Math.max(hz, c.view.hz)) {
        c.view = { ...c.view, hz };
        changed.add(c);
      }
    }
    this.stats = b.stats;
    if (this.clock.at === 0) this.epoch = Date.now() - b.tMs;
    this.clock = { t: b.tMs, at: performance.now() };
    if (this.frozen) return;
    for (const c of changed) for (const l of c.listeners) l();
    for (const l of this.tick) l();
  }

  private setState(s: ChannelStatus): void {
    const c = this.channel(s.ch);
    c.view = { ...c.view, state: s.state, detail: s.detail, replyId: s.replyId };
  }

  private add(s: Sample): Channel {
    const c = this.channel(s.ch);
    c.t.push(s.tMs);
    c.v.push(s.v);
    if (c.t[0]! < s.tMs - HISTORY_MS - 30_000) {
      // Cut in blocks, not one by one.
      const keep = c.t.findIndex((t) => t >= s.tMs - HISTORY_MS);
      c.t.splice(0, keep);
      c.v.splice(0, keep);
    }
    const w = c.view;
    c.view = s.v === null ? { ...w, last: s } : {
      ...w,
      last: s,
      decimals: Math.max(w.decimals, decimalsFor(s.v)),
      min: w.min === null ? s.v : Math.min(w.min, s.v),
      max: w.max === null ? s.v : Math.max(w.max, s.v),
      sum: w.sum + s.v,
      count: w.count + 1,
    };
    return c;
  }

  get paused(): boolean {
    return this.frozen !== null;
  }

  view(ch: number | undefined): ChannelView {
    if (ch === undefined) return EMPTY;
    return (this.frozen ? this.frozen.views.get(ch) : this.channels.get(ch)?.view) ?? EMPTY;
  }

  pause(on: boolean): void {
    this.frozen = on ? { now: this.now(), views: new Map([...this.channels].map(([ch, c]) => [ch, c.view])) } : null;
    for (const c of this.channels.values()) for (const l of c.listeners) l();
    for (const l of this.tick) l();
  }

  /** The oldest time that is still in memory. */
  oldest(): number {
    return Math.min(this.now(), ...[...this.channels.values()].flatMap((c) => (c.t.length ? [c.t[0]!] : [])));
  }

  /** Times and values from `from` on, plus the one before, so that a line enters from the left edge. */
  since(ch: number, from: number): { t: number[]; v: (number | null)[] } {
    const c = this.channels.get(ch);
    if (!c) return { t: [], v: [] };
    let lo = 0;
    let hi = c.t.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (c.t[mid]! < from) lo = mid + 1;
      else hi = mid;
    }
    const i = Math.max(0, lo - 1);
    return { t: c.t.slice(i), v: c.v.slice(i) };
  }

  /** Backend time now, so that charts move smoothly between batches. */
  now(): number {
    if (this.frozen) return this.frozen.now;
    return this.clock.at === 0 ? 0 : this.clock.t + Math.min(performance.now() - this.clock.at, 1000);
  }

  subscribe(ch: number | undefined, f: () => void): () => void {
    if (ch === undefined) return () => {};
    const { listeners } = this.channel(ch);
    listeners.add(f);
    return () => listeners.delete(f);
  }

  subscribeAll(f: () => void): () => void {
    this.tick.add(f);
    return () => this.tick.delete(f);
  }

  /** Starts minimum, maximum and average again. */
  resetStats(): void {
    for (const c of this.channels.values()) {
      c.view = { ...c.view, min: null, max: null, sum: 0, count: 0 };
      for (const l of c.listeners) l();
    }
  }

  clear(): void {
    const old = [...this.channels.values()];
    this.channels.clear();
    this.stats = null;
    this.frozen = null;
    this.clock = { t: 0, at: 0 };
    for (const c of old) for (const l of c.listeners) l();
  }
}
