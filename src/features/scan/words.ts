import type { StatusView } from "../live/status.ts";
import type { CodeState } from "../live-data/types/CodeState.ts";
import type { ScannedModule } from "../live-data/types/ScannedModule.ts";

export const STATE_TEXT: Record<CodeState, string> = {
  active: "Active now",
  confirmed: "Confirmed",
  pending: "Pending",
  warning_light: "Warning light",
  stored: "Stored",
  permanent: "Permanent",
};

export const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** What the dot of a module says. "No codes" only when its memory was really read. */
export function moduleStatus(m: ScannedModule): StatusView {
  if (m.count > 0) return { tone: "warn", word: plural(m.count, "code") };
  switch (m.memory) {
    case "read":
      return { tone: "ok", word: "No codes" };
    case "needs_session":
      return { tone: "warn", word: "Needs permission" };
    case "locked":
      return { tone: "idle", word: "Locked by maker" };
    default:
      return { tone: "idle", word: "Codes not read" };
  }
}

/** Why the module's own memory says nothing. `null` when it was read. */
export function memoryText(m: ScannedModule): string | null {
  switch (m.memory) {
    case "read":
      return null;
    case "needs_session":
      return "Its fault memory needs an extended diagnostic session.";
    case "locked":
      return "The manufacturer has locked its fault memory.";
    case "not_supported":
      return "It does not support reading fault codes in a standard way.";
    case "refused":
      return "It refused to give its fault codes.";
    case "no_reply":
      return "It is there, but gave no reply when asked for fault codes.";
    case "unclear":
      return "Its reply does not follow the standard, so LKdiag shows no codes from it.";
  }
}

export const moduleTitle = (m: { name: string | null; sendId: string; extAddr: string | null }) =>
  m.name ?? `Module ${address(m)}`;

export const address = (m: { sendId: string; extAddr: string | null }) => (m.extAddr ? `${m.sendId}/${m.extAddr}` : m.sendId);

/** Modules with codes first, then those that could not be read. Otherwise in the order of the scan. */
export function byUrgency(list: readonly ScannedModule[]): ScannedModule[] {
  const rank = (m: ScannedModule) => (m.count > 0 ? 0 : m.memory === "read" ? 2 : 1);
  return [...list].sort((a, b) => rank(a) - rank(b));
}
