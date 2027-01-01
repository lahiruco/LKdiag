import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import type { ChannelView } from "./buffer.ts";
import { formatNumber } from "./format.ts";
import { type Limits, limitCrossed } from "./status.ts";

/** The one line on the detail card that says what needs attention, or nothing. */
export function attention(s: SignalSummary, w: ChannelView, limits: Limits | undefined): { text: string; alert: boolean } | null {
  const v = w.state === "live" ? (w.last?.v ?? null) : null;
  const crossed = limitCrossed(v, limits);
  if (crossed) {
    const limit = crossed === "low" ? limits!.low! : limits!.high!;
    return { alert: true, text: `${crossed === "low" ? "Below" : "Above"} your limit of ${formatNumber(limit)}${s.unit ? ` ${s.unit}` : ""}.` };
  }
  if (w.detail) return { alert: false, text: w.detail };
  if (w.last && !w.last.inRange) return { alert: false, text: "Outside the range that the definition declares. The definition may not fit this car." };
  const flag = s.flags.find((f) => f.severity !== "info");
  if (flag) return { alert: false, text: `${flag.detail}${/[.!?]$/.test(flag.detail) ? "" : "."}` };
  if (s.status === "unconfirmed") return { alert: false, text: "No recording confirms this definition for the chosen model and year." };
  return null;
}
