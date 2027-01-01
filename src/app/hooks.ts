import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { type AppError, toAppError } from "../features/live-data/api.ts";
import type { ChannelView } from "../features/live/buffer.ts";
import { buffer, useApp } from "./store.ts";

/** The live state of one signal. Renders only when that signal changes. */
export function useChannel(uid: string | null): ChannelView {
  const ch = useApp((s) => (uid === null ? undefined : s.channels[uid]));
  const subscribe = useCallback((f: () => void) => buffer.subscribe(ch, f), [ch]);
  return useSyncExternalStore(subscribe, () => buffer.view(ch));
}

export type Loaded<T> = { state: "loading" } | { state: "ready"; data: T } | { state: "failed"; error: AppError };

/** Runs `load` whenever `key` changes, and ignores answers that come too late. */
export function useLoad<T>(key: string, load: () => Promise<T>): Loaded<T> & { again: () => void } {
  const [round, setRound] = useState(0);
  const [result, setResult] = useState<{ key: string; value: Loaded<T> }>();
  const full = `${round} ${key}`;
  useEffect(() => {
    let current = true;
    load().then(
      (data) => current && setResult({ key: full, value: { state: "ready", data } }),
      (e) => current && setResult({ key: full, value: { state: "failed", error: toAppError(e) } }),
    );
    return () => {
      current = false;
    };
    // `load` is a new function every time. What it loads is fully named by `key`.
  }, [full]);
  const again = () => setRound((n) => n + 1);
  return result?.key === full ? { ...result.value, again } : { state: "loading", again };
}

export function useWide(query = "(min-width: 1000px)"): boolean {
  const subscribe = useCallback((f: () => void) => {
    const m = matchMedia(query);
    // Safari 13 does not have it. The layout then follows the size at the next render.
    m.addEventListener?.("change", f);
    return () => m.removeEventListener?.("change", f);
  }, [query]);
  return useSyncExternalStore(subscribe, () => matchMedia(query).matches);
}
