import { create } from "zustand";
import { type AppError, api, toAppError } from "../features/live-data/api.ts";
import type { ConnectTo } from "../features/live-data/types/ConnectTo.ts";
import type { ConnectionInfo } from "../features/live-data/types/ConnectionInfo.ts";
import type { LogState } from "../features/live-data/types/LogState.ts";
import type { Pace } from "../features/live-data/types/Pace.ts";
import type { SignalSummary } from "../features/live-data/types/SignalSummary.ts";
import type { Watchlist } from "../features/live-data/types/Watchlist.ts";
import { LiveBuffer } from "../features/live/buffer.ts";
import type { Limits } from "../features/live/status.ts";

export type Screen = "start" | "signals" | "live" | "logs";
export type LiveTab = "list" | "graphs" | "gauges";

/** `slug: null` is standard OBD-II only. */
export interface ChosenVehicle {
  slug: string | null;
  name: string;
  year: number | null;
  includeShared: boolean;
}

export type Connection =
  | { state: "off" }
  | { state: "connecting" }
  | { state: "on"; info: ConnectionInfo }
  | { state: "lost"; reason: string };

/** Signals of a saved list that the catalogue no longer has in this form. */
export interface ChangedSignal {
  uid: string;
  name: string;
  identifier: string;
}

interface AppStore {
  screen: Screen;
  vehicle: ChosenVehicle | null;
  connection: Connection;
  selected: SignalSummary[];
  channels: Record<string, number>;
  current: string | null;
  tab: LiveTab;
  pace: Pace;
  paused: boolean;
  limits: Record<string, Limits>;
  sessions: { extended: boolean; advanced: boolean };
  log: (LogState & { startedAt: number }) | null;
  search: string;
  changed: ChangedSignal[];
  error: AppError | null;
  notice: string | null;

  go: (screen: Screen) => void;
  setSearch: (text: string) => void;
  chooseVehicle: (v: ChosenVehicle) => void;
  connect: (to: ConnectTo) => Promise<void>;
  disconnect: () => Promise<void>;
  toggle: (s: SignalSummary) => void;
  clearSelection: () => void;
  openWatchlist: (w: Watchlist) => Promise<void>;
  setCurrent: (uid: string | null) => void;
  setTab: (t: LiveTab) => void;
  setPace: (p: Pace) => void;
  togglePause: () => void;
  setLimits: (uid: string, l: Limits | null) => void;
  allow: (s: { extended: boolean; advanced: boolean }) => Promise<void>;
  startLog: () => Promise<void>;
  stopLog: () => Promise<void>;
  dismiss: () => void;
}

export const buffer = new LiveBuffer();

/** More than this on one adapter gives each value too rarely to be useful. */
export const MOST_SIGNALS = 100;

export const useApp = create<AppStore>()((set, get) => {
  const fail = (e: unknown) => set({ error: toAppError(e) });

  // Changes come faster than the adapter can take them. Only the newest choice is sent.
  let sending = false;
  let waiting = false;
  async function sync(): Promise<void> {
    if (get().connection.state !== "on") return;
    if (sending) {
      waiting = true;
      return;
    }
    sending = true;
    try {
      do {
        waiting = false;
        const { vehicle, selected, pace, tab, current } = get();
        const uids = selected.map((s) => s.uid);
        const started = await api.liveUpdate({
          slug: vehicle?.slug ?? null,
          year: vehicle?.year ?? null,
          includeShared: vehicle?.includeShared ?? false,
          uids,
          focus: tab === "list" ? (current ? [current] : []) : uids,
          pace,
        });
        set({ channels: started.channels as Record<string, number> });
      } while (waiting);
    } catch (e) {
      fail(e);
    } finally {
      sending = false;
    }
  }

  return {
    screen: "start",
    vehicle: null,
    connection: { state: "off" },
    selected: [],
    channels: {},
    current: null,
    tab: "list",
    pace: "normal",
    paused: false,
    limits: {},
    sessions: { extended: false, advanced: false },
    log: null,
    search: "",
    changed: [],
    error: null,
    notice: null,

    go: (screen) => set({ screen, notice: null }),
    setSearch: (search) => set({ search, screen: "signals" }),

    chooseVehicle: (vehicle) => {
      const old = get().vehicle;
      if (old && old.slug === vehicle.slug && old.year === vehicle.year && old.includeShared === vehicle.includeShared) return;
      // Limits and permissions belong to one car.
      set({ vehicle, selected: [], channels: {}, current: null, limits: {}, changed: [], search: "" });
      if (get().sessions.extended || get().sessions.advanced) void get().allow({ extended: false, advanced: false });
      void sync();
    },

    connect: async (to) => {
      await get().disconnect();
      set({ connection: { state: "connecting" }, error: null });
      try {
        const { vehicle } = get();
        const [info, demo] = await api.connect(to, vehicle?.slug ?? null, vehicle?.year ?? null);
        buffer.clear();
        set({ paused: false });
        if (demo) {
          get().chooseVehicle({ slug: demo.slug, name: await vehicleName(demo.slug), year: demo.year, includeShared: false });
        }
        const v = get().vehicle;
        const empty = {
          slug: v?.slug ?? null, year: v?.year ?? null, includeShared: false, uids: [], focus: [], pace: get().pace,
        };
        await api.liveStart(empty, (batch) => {
          buffer.push(batch);
          if (batch.ended !== null) {
            set({ connection: { state: "lost", reason: batch.ended }, channels: {}, log: null, sessions: { extended: false, advanced: false } });
          }
        });
        set({ connection: { state: "on", info } });
        await sync();
      } catch (e) {
        set({ connection: { state: "off" } });
        fail(e);
      }
    },

    disconnect: async () => {
      if (get().log) await get().stopLog();
      if (get().connection.state === "on") await api.disconnect().catch(fail);
      buffer.clear();
      set({ connection: { state: "off" }, channels: {}, sessions: { extended: false, advanced: false } });
    },

    toggle: (s) => {
      const { selected, current } = get();
      if (selected.some((x) => x.uid === s.uid)) {
        const rest = selected.filter((x) => x.uid !== s.uid);
        set({ selected: rest, current: current === s.uid ? (rest[0]?.uid ?? null) : current });
      } else if (selected.length >= MOST_SIGNALS) {
        set({ notice: `You can read ${MOST_SIGNALS} signals at once. Remove one to add another.` });
        return;
      } else {
        set({ selected: [...selected, s], current: current ?? s.uid });
      }
      void sync();
    },

    clearSelection: () => {
      set({ selected: [], current: null, changed: [] });
      void sync();
    },

    openWatchlist: async (w) => {
      const { vehicle } = get();
      try {
        const page = await api.listSignals({
          ...(vehicle?.slug ? { slug: vehicle.slug } : {}),
          ...(vehicle?.year ? { year: vehicle.year } : {}),
          includeShared: vehicle?.includeShared ?? false,
          uids: w.items.map((i) => i.uid),
          limit: 500,
        });
        const found = new Map(page.items.map((s) => [s.uid, s]));
        const selected = w.items.flatMap((i) => found.get(i.uid) ?? []).filter((s) => s.blocked === null);
        const limits: Record<string, Limits> = {};
        for (const i of w.items) if (i.low !== null || i.high !== null) limits[i.uid] = { low: i.low, high: i.high };
        set({
          selected, limits, current: selected[0]?.uid ?? null, screen: "live",
          changed: w.items.filter((i) => !found.has(i.uid)),
        });
        void sync();
      } catch (e) {
        fail(e);
      }
    },

    setCurrent: (current) => {
      set({ current });
      void sync();
    },
    setTab: (tab) => {
      set({ tab });
      void sync();
    },
    setPace: (pace) => {
      set({ pace });
      void sync();
    },
    togglePause: () => {
      const paused = !get().paused;
      buffer.pause(paused);
      set({ paused });
    },
    setLimits: (uid, l) => {
      const { [uid]: _, ...rest } = get().limits;
      set({ limits: l ? { ...rest, [uid]: l } : rest });
    },

    allow: async (sessions) => {
      if (get().connection.state !== "on") return;
      try {
        await api.allowSessions(sessions.extended, sessions.advanced);
        set({ sessions });
      } catch (e) {
        fail(e);
      }
    },

    startLog: async () => {
      try {
        set({ log: { ...(await api.logStart()), startedAt: Date.now() } });
      } catch (e) {
        fail(e);
      }
    },
    stopLog: async () => {
      try {
        const end = await api.logStop();
        set({
          log: null,
          notice: end && !end.error ? `Log saved with ${end.saved.toLocaleString("en")} values. You find it under Logs.` : null,
        });
        if (end?.error) fail({ code: "log", message: `The log is not complete. ${end.error}` });
      } catch (e) {
        set({ log: null });
        fail(e);
      }
    },
    dismiss: () => set({ error: null, notice: null }),
  };
});

/** "Ford F-150" for the slug "ford-f-150". A slug that the catalogue no longer has stays as it is. */
export async function vehicleName(slug: string): Promise<string> {
  for (const make of await api.listMakes()) {
    if (!slug.startsWith(`${make.slug}-`)) continue;
    const model = (await api.listVehicles(make.slug)).find((v) => v.slug === slug);
    if (model) return `${make.name} ${model.name}`;
  }
  return slug;
}

/** The part of a query that names the vehicle. */
export function vehicleQuery(v: ChosenVehicle | null): { slug?: string; year?: number; includeShared: boolean } {
  return {
    ...(v?.slug ? { slug: v.slug } : {}),
    ...(v?.year ? { year: v.year } : {}),
    includeShared: v?.includeShared ?? false,
  };
}
