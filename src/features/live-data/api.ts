import { Channel, invoke } from "@tauri-apps/api/core";
import type { CatalogueInfo } from "./types/CatalogueInfo.ts";
import type { CategoryCount } from "./types/CategoryCount.ts";
import type { Make } from "./types/Make.ts";
import type { ResolvedList } from "./types/ResolvedList.ts";
import type { SignalDetail } from "./types/SignalDetail.ts";
import type { SignalPage } from "./types/SignalPage.ts";
import type { SignalQuery } from "./types/SignalQuery.ts";
import type { Vehicle } from "./types/Vehicle.ts";
import type { ConnectTo } from "./types/ConnectTo.ts";
import type { ConnectionInfo } from "./types/ConnectionInfo.ts";
import type { CsvOptions } from "./types/CsvOptions.ts";
import type { DemoVehicle } from "./types/DemoVehicle.ts";
import type { Exported } from "./types/Exported.ts";
import type { LiveBatch } from "./types/LiveBatch.ts";
import type { LiveRequest } from "./types/LiveRequest.ts";
import type { LiveStarted } from "./types/LiveStarted.ts";
import type { LogInfo } from "./types/LogInfo.ts";
import type { LogState } from "./types/LogState.ts";
import type { Sample } from "./types/Sample.ts";
import type { ScanReport } from "./types/ScanReport.ts";
import type { ScanUpdate } from "./types/ScanUpdate.ts";
import type { SerialPort } from "./types/SerialPort.ts";
import type { WatchItem } from "./types/WatchItem.ts";
import type { Watchlist } from "./types/Watchlist.ts";

/** What every backend call rejects with. */
export interface AppError {
  code: string;
  message: string;
}

export function toAppError(e: unknown): AppError {
  if (typeof e === "object" && e !== null && "code" in e && "message" in e) {
    return { code: String(e.code), message: String(e.message) };
  }
  return { code: "unknown", message: e instanceof Error ? e.message : String(e) };
}

export const api = {
  catalogueInfo: () => invoke<CatalogueInfo>("catalogue_info"),
  listMakes: () => invoke<Make[]>("list_makes"),
  listVehicles: (make: string) => invoke<Vehicle[]>("list_vehicles", { make }),
  resolveVehicle: (slug: string | null, year: number | null, includeShared: boolean) =>
    invoke<ResolvedList[]>("resolve_vehicle", { slug, year, includeShared }),
  listSignals: (query: SignalQuery) => invoke<SignalPage>("list_signals", { query }),
  listCategories: (query: SignalQuery) => invoke<CategoryCount[]>("list_categories", { query }),
  getSignal: (uid: string) => invoke<SignalDetail>("get_signal", { uid }),

  listPorts: () => invoke<SerialPort[]>("list_ports"),
  connect: (to: ConnectTo, slug: string | null, year: number | null) =>
    invoke<[ConnectionInfo, DemoVehicle | null]>("connect", { to, slug, year }),
  disconnect: () => invoke<void>("disconnect"),
  voltage: () => invoke<number | null>("voltage"),
  liveStart: (request: LiveRequest, onBatch: (b: LiveBatch) => void) =>
    invoke<LiveStarted>("live_start", { request, channel: new Channel<LiveBatch>(onBatch) }),
  liveUpdate: (request: LiveRequest) => invoke<LiveStarted>("live_update", { request }),
  liveStop: () => invoke<void>("live_stop"),
  liveHistory: (ch: number) => invoke<Sample[]>("live_history", { ch }),
  allowSessions: (extended: boolean, advanced: boolean) => invoke<void>("allow_sessions", { extended, advanced }),

  /** Resolves when the scan has ended, also when it was stopped. */
  scanStart: (slug: string | null, year: number | null, includeShared: boolean, onUpdate: (u: ScanUpdate) => void) =>
    invoke<ScanReport>("scan_start", { slug, year, includeShared, channel: new Channel<ScanUpdate>(onUpdate) }),
  scanStop: () => invoke<void>("scan_stop"),
  scanSave: (vehicle: string, when: string) => invoke<string>("scan_save", { vehicle, when }),

  logStart: () => invoke<LogState>("log_start"),
  logStop: () => invoke<LogState | null>("log_stop"),
  logStatus: () => invoke<LogState | null>("log_status"),
  logList: () => invoke<LogInfo[]>("log_list"),
  logDelete: (id: number) => invoke<void>("log_delete", { id }),
  exportCsv: (id: number, options: CsvOptions) => invoke<Exported>("export_csv", { id, options }),

  watchlists: () => invoke<Watchlist[]>("watchlist_list"),
  saveWatchlist: (id: number | null, name: string, slug: string | null, items: WatchItem[]) =>
    invoke<number>("watchlist_save", { id, name, slug, items }),
  deleteWatchlist: (id: number) => invoke<void>("watchlist_delete", { id }),
};
