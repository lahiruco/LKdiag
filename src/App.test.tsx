import { mockIPC } from "@tauri-apps/api/mocks";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, expect, test } from "vitest";
import { App } from "./App.tsx";
import { useApp } from "./app/store.ts";
import type { Vehicle } from "./features/live-data/types/Vehicle.ts";
import { signal } from "./test/samples.ts";

const first = useApp.getState();
beforeEach(() => useApp.setState(first, true));

const MODELS: Vehicle[] = [
  { slug: "test-own", name: "Own", state: "own_list", signals: 1234, confirmed: 617, hasSharedList: true },
  { slug: "test-shared", name: "Shared", state: "shared_only", signals: 0, confirmed: 0, hasSharedList: true },
  { slug: "test-none", name: "None", state: "no_data", signals: 0, confirmed: 0, hasSharedList: false },
];

const calls: [string, unknown][] = [];

/** A backend with one make. `answers` replaces single commands. */
function backend(answers: Record<string, (args: never) => unknown> = {}) {
  const all: Record<string, (args: never) => unknown> = {
    catalogue_info: () => ({ catalogueVersion: "2027.01.01", signals: 27296, modelsWithData: 637, makes: 80, heavyDuty: 0, attribution: "From the OBDb." }),
    list_ports: () => [],
    list_makes: () => [{ slug: "test", name: "Testmake" }],
    list_vehicles: () => MODELS,
    list_categories: () => [{ category: "Engine", signals: 1 }],
    list_signals: () => ({ total: 1, items: [signal()] }),
    watchlist_list: () => [],
    log_list: () => [],
    ...answers,
  };
  calls.length = 0;
  mockIPC((command, args) => {
    calls.push([command, args]);
    return all[command]?.(args as never) ?? null;
  });
}

const button = (name: string | RegExp) => screen.findByRole("button", { name });

test("the settings show the catalogue and its credit", async () => {
  backend();
  render(<App />);
  fireEvent.click(await button("Settings"));
  expect(await screen.findByText(/27,296 signals/)).toBeTruthy();
  expect(screen.getByText(/From the OBDb\./)).toBeTruthy();
  expect(screen.getByText(/The data was changed/)).toBeTruthy();
});

test("explains a catalogue that does not open", async () => {
  backend({ catalogue_info: () => Promise.reject({ code: "catalogue_missing", message: "The PID catalogue was not found." }) });
  render(<App />);
  expect((await screen.findByRole("alert")).textContent).toContain("was not found");
});

test("the picker tells the three states of a model apart", async () => {
  backend();
  render(<App />);
  expect(await screen.findByText("Heavy duty: no definitions installed")).toBeTruthy();
  fireEvent.click(await button("Testmake"));

  const own = await button(/^Own/);
  expect(own.textContent).toContain("1,234 signals, 50% confirmed");
  fireEvent.click(own);
  expect(screen.getByText(/has a shared list|own list/)).toBeTruthy();
  expect((screen.getByRole("checkbox", { name: /Try shared list/ }) as HTMLInputElement).checked).toBe(false);
  await button("Show signals");

  const shared = await button(/^Shared/);
  expect(shared.textContent).toContain("Shared list only");
  fireEvent.click(shared);
  expect(screen.getByText(/not checked for this model/)).toBeTruthy();
  await button("Show signals");
  fireEvent.click(screen.getByRole("checkbox", { name: /Try shared list/ }));
  await button("Use standard OBD-II");

  const none = await button(/^None/);
  expect(none.textContent).toContain("No data yet");
  fireEvent.click(none);
  expect(screen.queryByRole("checkbox", { name: /Try shared list/ })).toBeNull();
  fireEvent.click(await button("Use standard OBD-II"));
  expect(useApp.getState()).toMatchObject({ screen: "signals", vehicle: { slug: "test-none", includeShared: false } });
});

test("live values without a connection say what to do next", async () => {
  backend();
  render(<App />);
  act(() => useApp.setState({ screen: "live" }));
  expect(await screen.findByText("No signals chosen")).toBeTruthy();
  act(() => useApp.setState({ selected: [signal()], current: "a" }));
  expect(screen.getByText(/Not connected, so there are no live values yet/)).toBeTruthy();
  const row = within(screen.getByRole("list", { name: "Live values" }));
  expect(row.getByText("–")).toBeTruthy();
  expect(row.getByText("Waiting")).toBeTruthy();
});

test("an extended session needs one clear yes, and a maker session is off", async () => {
  backend();
  render(<App />);
  act(() => useApp.setState({
    screen: "live", selected: [signal({ session: "03" }), signal({ uid: "b", session: "C0" })], current: "a",
    connection: { state: "on", info: { adapter: "Test", demo: false, voltage: null, bus: "can11", bitrate: 500_000, standardPids: 1, limits: [] } },
  }));
  expect(screen.getByText(/1 signal needs a manufacturer session/)).toBeTruthy();
  fireEvent.click(await button("Allow…"));
  expect(calls.some(([c]) => c === "allow_sessions")).toBe(false);
  await act(async () => fireEvent.click(await button("Allow for this connection")));
  expect(calls.filter(([c]) => c === "allow_sessions")).toEqual([["allow_sessions", { extended: true, advanced: false }]]);
});

test("space pauses, but not while a button has the focus", async () => {
  backend();
  render(<App />);
  act(() => useApp.setState({ screen: "live", selected: [signal()], current: "a" }));
  fireEvent.keyDown(document.body, { key: " " });
  expect(useApp.getState().paused).toBe(true);
  fireEvent.keyDown(await button("Go on"), { key: " " });
  expect(useApp.getState().paused).toBe(true);
});
