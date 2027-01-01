import { describe, expect, test } from "vitest";
import { buffer } from "../../app/store.ts";
import { batch, sample, signal } from "../../test/samples.ts";
import { attention } from "./attention.ts";
import { HISTORY_MS, LiveBuffer } from "./buffer.ts";
import { aligned, thin } from "./Chart.tsx";
import { decimalsFor, formatDuration, formatNumber, formatRate } from "./format.ts";
import { chartGroups } from "./LiveBoard.tsx";
import { gaugeScale } from "./scale.ts";
import { type StatusInput, statusOf } from "./status.ts";
import { valueText } from "./Value.tsx";

describe("status", () => {
  const live: StatusInput = { state: "live", status: "confirmed", quality: "ok", value: 50 };

  test("says live only for a good answer of a known definition", () => {
    expect(statusOf(live)).toEqual({ tone: "ok", word: "Live" });
    expect(statusOf({ ...live, status: "standard" }).word).toBe("Live");
    expect(statusOf({ ...live, status: "unconfirmed" })).toEqual({ tone: "warn", word: "Not confirmed" });
  });

  test("a failed reading is never live", () => {
    expect(statusOf({ ...live, quality: "timeout", value: null })).toEqual({ tone: "idle", word: "No reply" });
    for (const quality of ["no_data", "refused", "short_reply"] as const) {
      expect(statusOf({ ...live, quality, value: null })).toEqual({ tone: "idle", word: "No data" });
    }
  });

  test("the alert colour needs a limit that the user set", () => {
    expect(statusOf({ ...live, value: 1e9 }).tone).toBe("ok");
    const limits = { low: 10, high: 90 };
    expect(statusOf({ ...live, limits }).word).toBe("Live");
    expect(statusOf({ ...live, value: 90, limits }).word).toBe("Live");
    expect(statusOf({ ...live, value: 90.1, limits })).toEqual({ tone: "alert", word: "Limit crossed" });
    expect(statusOf({ ...live, value: 9, limits: { low: 10, high: null } }).tone).toBe("alert");
    expect(statusOf({ ...live, value: 99, status: "unconfirmed", limits }).word).toBe("Limit crossed");
    expect(statusOf({ ...live, quality: "timeout", value: null, limits }).tone).toBe("idle");
  });

  test("every other state has its own word and is never green", () => {
    const states = ["waiting", "no_reply", "not_supported", "locked", "refused", "needs_session", "unavailable"] as const;
    const views = states.map((state) => statusOf({ ...live, state }));
    expect(new Set(views.map((v) => v.word)).size).toBe(states.length);
    expect(views.every((v) => v.tone !== "ok" && v.tone !== "alert")).toBe(true);
  });
});

describe("numbers", () => {
  test.each([
    [0, "0"], [-0.0001, "0.000"], [46, "46"], [-30, "\u221230"], [7.843137, "7.84"], [0.1234, "0.123"], [15.118, "15.12"],
    [102.5, "102.5"], [4051, "4,051"], [4051.7, "4,052"], [1234567, "1,234,567"], [0.5, "0.5"],
  ])("%d is shown as %s", (v, text) => expect(formatNumber(v)).toBe(text));

  test("a signal keeps its decimals, so the number does not jump", () => {
    expect(formatNumber(12, 2)).toBe("12.00");
    expect(decimalsFor(0.1 + 0.2)).toBe(1);
  });

  test("rates and times", () => {
    expect([4, 1, 0.5, 0.1, 0.005, 0].map(formatRate)).toEqual(["4.0 per s", "1.0 per s", "Every 2 s", "Every 10 s", "Every 3 min", "No updates"]);
    expect([0, 61_000, 3_725_000].map(formatDuration)).toEqual(["0:00", "1:01", "1:02:05"]);
  });
});

describe("buffer", () => {
  const LIVE = { states: [{ ch: 0, state: "live" as const, detail: null, replyId: "7E8" }] };

  test("a failed reading shows no number and does not count", () => {
    const b = new LiveBuffer();
    b.push(batch([sample(0, 10), sample(100, 20)], LIVE));
    expect(valueText(signal(), b.view(0))).toEqual({ text: "20", unit: "rpm" });
    b.push(batch([sample(200, null)]));
    expect(valueText(signal(), b.view(0)).text).toBe("–");
    expect(b.view(0)).toMatchObject({ min: 10, max: 20, sum: 30, count: 2 });
  });

  test("keeps ten minutes, also in a long session", () => {
    const b = new LiveBuffer();
    for (let t = 0; t <= 3 * HISTORY_MS; t += 1000) b.push(batch([sample(t, t)]));
    const { t } = b.since(0, 0);
    expect(t.length).toBeGreaterThanOrEqual(600);
    expect(t.length).toBeLessThan(640);
    expect(t.at(-1)).toBe(3 * HISTORY_MS);
  });

  test("a pause freezes the screen and loses nothing", () => {
    const b = new LiveBuffer();
    b.push(batch([sample(0, 1)], LIVE));
    b.pause(true);
    b.push(batch([sample(100, 2)]));
    expect(b.view(0).last?.v).toBe(1);
    b.pause(false);
    expect(b.view(0).last?.v).toBe(2);
    expect(b.since(0, 0).v).toEqual([1, 2]);
  });

  test("a failed reading stays a gap in a chart with other lines", () => {
    buffer.clear();
    buffer.push(batch([sample(0, 1), sample(50, 7, { ch: 1 }), sample(100, null), sample(150, 8, { ch: 1 }), sample(200, 3)]));
    const [x, a, b] = aligned([0, 1], 0, 200);
    expect(x).toHaveLength(5);
    // uPlot widens the gap to the times of the other line.
    expect([...a!]).toEqual([1, null, null, null, 3]);
    expect([...b!]).toEqual([undefined, 7, undefined, 8, undefined]);
    // A line without samples keeps its place.
    expect(aligned([5, 0], 0, 200)).toHaveLength(3);
    buffer.clear();
  });
});

test("a chart with fewer points keeps every peak and every gap", () => {
  const t = Array.from({ length: 1000 }, (_, i) => i * 10);
  const v: (number | null)[] = t.map((_, i) => Math.sin(i / 50));
  v[333] = 99;
  v[777] = -99;
  v[500] = null;
  const out = thin(t, v, 200);
  expect(out.t.length).toBeLessThan(110);
  expect(out.v).toContain(99);
  expect(out.v).toContain(-99);
  expect(out.v.filter((x) => x === null)).toHaveLength(1);
  expect(out.t.every((x, i) => i === 0 || x > out.t[i - 1]!)).toBe(true);
  // Only real samples, each at its own time.
  expect(out.t.every((x, i) => v[x / 10] === out.v[i])).toBe(true);
  // Few points stay as they are.
  expect(thin(t, v, 1).t).toBe(t);
});

describe("gauge scale", () => {
  const unseen = { min: null, max: null };

  test("uses the user's limits first, with room to show a crossing", () => {
    expect(gaugeScale({ declaredMin: 0, declaredMax: 255, unit: "°C" }, unseen, { low: 0, high: 100 })).toEqual({ min: -10, max: 110, source: "limits" });
  });

  test("uses a declared range only when it is realistic for the unit", () => {
    expect(gaugeScale({ declaredMin: -40, declaredMax: 215, unit: "°C" }, unseen, undefined)).toEqual({ min: -40, max: 215, source: "declared" });
    expect(gaugeScale({ declaredMin: 0, declaredMax: 65_535, unit: "rpm" }, unseen, undefined)).toBeNull();
    expect(gaugeScale({ declaredMin: 0, declaredMax: 65_535, unit: "rpm" }, { min: 700, max: 4051 }, undefined)).toMatchObject({ source: "auto" });
    expect(gaugeScale({ declaredMin: 0, declaredMax: 100, unit: null }, unseen, undefined)).toBeNull();
  });

  test("the scale from seen values holds them all", () => {
    for (const [min, max] of [[0, 0], [5, 5], [-3, 12], [700, 4051], [-20, -10]] as const) {
      const s = gaugeScale({ declaredMin: null, declaredMax: null, unit: null }, { min, max }, undefined)!;
      expect(s.min).toBeLessThanOrEqual(min);
      expect(s.max).toBeGreaterThanOrEqual(max);
      expect(s.max).toBeGreaterThan(s.min);
    }
  });
});

test("signals share a chart only with the same unit", () => {
  const list = [
    signal({ uid: "1" }), signal({ uid: "2", unit: "°C" }), signal({ uid: "3" }), signal({ uid: "4", unit: null }), signal({ uid: "5", unit: null }),
    signal({ uid: "6", kind: "enum" }),
  ];
  expect(chartGroups(list).map((g) => g.map((s) => s.uid))).toEqual([["1", "3"], ["2"], ["4"], ["5"], ["6"]]);
});

test("the detail card says one thing, the most important first", () => {
  const b = new LiveBuffer();
  b.push(batch([sample(0, 95, { inRange: false })], { states: [{ ch: 0, state: "live", detail: null, replyId: null }] }));
  const w = b.view(0);
  const s = signal({ status: "unconfirmed", unit: "°C" });
  expect(attention(s, w, { low: null, high: 90 })).toEqual({ alert: true, text: "Above your limit of 90 °C." });
  expect(attention(s, w, undefined)).toMatchObject({ alert: false, text: expect.stringContaining("Outside the range") });
  const fine = { ...w, last: sample(0, 50) };
  expect(attention(s, fine, undefined)?.text).toContain("No recording confirms");
  expect(attention(signal(), fine, undefined)).toBeNull();
});
