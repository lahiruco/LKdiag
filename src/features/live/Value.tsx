import type { SignalSummary } from "../live-data/types/SignalSummary.ts";
import type { ChannelView } from "./buffer.ts";
import { formatNumber } from "./format.ts";
import css from "./live.module.css";

/** The newest reading. After a failed reading there is no number, because the old one may be wrong by now. */
export function valueText(s: Pick<SignalSummary, "unit">, w: ChannelView): { text: string; unit: string } {
  const last = w.last;
  if (!last || w.state !== "live") return { text: "–", unit: "" };
  if (last.label) return { text: last.label, unit: "" };
  if (last.v === null) return { text: "–", unit: "" };
  if (s.unit === "hex") return { text: `0x${Math.round(last.v).toString(16).toUpperCase()}`, unit: "" };
  return { text: formatNumber(last.v, w.decimals), unit: s.unit ?? "" };
}

export function Value({ signal, view, big }: { signal: SignalSummary; view: ChannelView; big?: boolean }) {
  const { text, unit } = valueText(signal, view);
  const long = text.length > 9;
  return (
    <span className={`${big ? css.big : css.value} ${long ? css.long : ""}`} title={long ? text : undefined}>
      <b>{text}</b> {unit}
    </span>
  );
}
