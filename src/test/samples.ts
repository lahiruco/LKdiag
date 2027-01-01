import type { LiveBatch } from "../features/live-data/types/LiveBatch.ts";
import type { Sample } from "../features/live-data/types/Sample.ts";
import type { SignalSummary } from "../features/live-data/types/SignalSummary.ts";

/** Invented signals, only for tests. */
export function signal(s: Partial<SignalSummary> = {}): SignalSummary {
  return {
    uid: "a", name: "Test speed", category: "Engine", module: null, sendId: "7E0", replyId: "7E8", extAddr: null, transport: "can11",
    service: "22", identifier: "F40C", session: null, kind: "number", unit: "rpm", unitKnown: true, list: "standard", status: "confirmed",
    confirmedYears: null, suggestedMetric: null, pollIntervalS: 1, corrected: false, blocked: null, flags: [], ...s,
  };
}

export function sample(tMs: number, v: number | null, more: Partial<Sample> = {}): Sample {
  return { ch: 0, tMs, v, raw: v, inRange: true, q: v === null ? "timeout" : "ok", ...more };
}

export function batch(samples: Sample[], more: Partial<LiveBatch> = {}): LiveBatch {
  return {
    tMs: samples.at(-1)?.tMs ?? 0, samples, states: [], ended: null,
    stats: { requestsPerSecond: 10, timeouts: 0, lostReplies: 0, channelHz: {}, stretch: 1 }, ...more,
  };
}
