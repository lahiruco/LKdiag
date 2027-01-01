import { invoke } from "@tauri-apps/api/core";
import type { CatalogueInfo } from "./types/CatalogueInfo.ts";
import type { CategoryCount } from "./types/CategoryCount.ts";
import type { Make } from "./types/Make.ts";
import type { ResolvedList } from "./types/ResolvedList.ts";
import type { SignalDetail } from "./types/SignalDetail.ts";
import type { SignalPage } from "./types/SignalPage.ts";
import type { SignalQuery } from "./types/SignalQuery.ts";
import type { Vehicle } from "./types/Vehicle.ts";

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
};
