import type { Vehicle } from "../live-data/types/Vehicle.ts";

const n = new Intl.NumberFormat("en");

/** What the catalogue has for a model, in a few words. */
export function vehicleText(v: Pick<Vehicle, "state" | "signals" | "confirmed">): string {
  switch (v.state) {
    case "own_list":
      return `${n.format(v.signals)} ${v.signals === 1 ? "signal" : "signals"}, ${Math.round((100 * v.confirmed) / Math.max(v.signals, 1))}% confirmed`;
    case "shared_only":
      return "Shared list only";
    case "no_data":
      return "No data yet";
  }
}

/** What that means for the person, and what they can do. */
export function vehicleHint(v: Pick<Vehicle, "state" | "hasSharedList">): string {
  switch (v.state) {
    case "own_list":
      return v.hasSharedList ? "The make also has a shared list. It is not checked for this model." : "This model has its own list.";
    case "shared_only":
      return "There is no list for this model. You can try the list of the make. It is not checked for this model.";
    case "no_data":
      return "There is no list for this model. The standard OBD-II values may still work.";
  }
}
