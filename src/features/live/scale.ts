import type { Limits } from "./status.ts";

export interface Scale {
  min: number;
  max: number;
  /** Where the ends come from. Always shown. */
  source: "limits" | "declared" | "auto";
}

/**
 * The widest declared range that still makes a readable dial, per unit. Only for drawing. These are not normal values,
 * and a range such as 0 to 65,535 is a storage limit that says nothing about the car.
 */
const WIDEST: Record<string, number> = {
  "%": 200, "°C": 400, "°F": 700, V: 1000, A: 1200, rpm: 12_000, "km/h": 400, mph: 250, bar: 300, kPa: 1000, psi: 200,
  "°": 1080, g: 20, kW: 1000, "N·m": 2000, "L/h": 100, Hz: 1000,
};

function nice(span: number): number {
  const step = 10 ** Math.floor(Math.log10(span));
  return [1, 2, 2.5, 5, 10].map((m) => m * step).find((s) => s >= span)!;
}

export function gaugeScale(
  s: { declaredMin: number | null; declaredMax: number | null; unit: string | null },
  seen: { min: number | null; max: number | null },
  limits: Limits | undefined,
): Scale | null {
  if (limits?.low != null && limits.high != null && limits.high > limits.low) {
    // A tenth of room on both sides, so a crossed limit is still on the dial.
    const room = (limits.high - limits.low) * 0.1;
    return { min: limits.low - room, max: limits.high + room, source: "limits" };
  }
  const { declaredMin: lo, declaredMax: hi } = s;
  const holds = (v: number | null) => v === null || (lo !== null && hi !== null && v >= lo && v <= hi);
  const widest = s.unit === null ? undefined : WIDEST[s.unit];
  if (lo !== null && hi !== null && hi > lo && widest !== undefined && hi - lo <= widest && holds(seen.min) && holds(seen.max)) {
    return { min: lo, max: hi, source: "declared" };
  }
  if (seen.min === null || seen.max === null) return null;
  const span = Math.max(seen.max - seen.min, Math.abs(seen.max) * 0.1, 1e-3);
  const step = nice(span) / 5;
  const min = Math.floor(seen.min / step) * step;
  return { min, max: Math.max(Math.ceil(seen.max / step) * step, min + step), source: "auto" };
}
