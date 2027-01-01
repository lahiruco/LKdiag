import type { ChannelState } from "../live-data/types/ChannelState.ts";
import type { Quality } from "../live-data/types/Quality.ts";
import type { Status } from "../live-data/types/Status.ts";

/** A colour token and the word that always stands beside it. */
export interface StatusView {
  tone: "ok" | "warn" | "alert" | "idle";
  word: string;
}

export interface Limits {
  low: number | null;
  high: number | null;
}

export interface StatusInput {
  state: ChannelState;
  status: Status;
  /** Newest sample, if there is one. */
  quality: Quality | null;
  value: number | null;
  limits?: Limits | undefined;
}

export function limitCrossed(v: number | null, limits: Limits | undefined): "low" | "high" | null {
  if (v === null || !limits) return null;
  if (limits.low !== null && v < limits.low) return "low";
  if (limits.high !== null && v > limits.high) return "high";
  return null;
}

/**
 * What the dot says. LKdiag does not know what is normal for a car, so nothing here calls a value good or bad:
 * the alert colour needs a limit that the user has set.
 */
export function statusOf(s: StatusInput): StatusView {
  switch (s.state) {
    case "waiting":
      return { tone: "idle", word: "Waiting" };
    case "no_reply":
      return { tone: "idle", word: "No reply" };
    case "not_supported":
      return { tone: "idle", word: "Not in this car" };
    case "locked":
      return { tone: "idle", word: "Locked by maker" };
    case "refused":
      return { tone: "idle", word: "Refused for now" };
    case "needs_session":
      return { tone: "warn", word: "Needs permission" };
    case "unavailable":
      return { tone: "idle", word: "Not available" };
    case "live":
  }
  if (s.quality === "timeout") return { tone: "idle", word: "No reply" };
  if (s.quality !== null && s.quality !== "ok") return { tone: "idle", word: "No data" };
  if (limitCrossed(s.value, s.limits)) return { tone: "alert", word: "Limit crossed" };
  return s.status === "unconfirmed" ? { tone: "warn", word: "Not confirmed" } : { tone: "ok", word: "Live" };
}

export const STATUS_TEXT: Record<Status, string> = {
  standard: "Standard",
  confirmed: "Confirmed",
  unconfirmed: "Not confirmed",
};
