import { mockIPC } from "@tauri-apps/api/mocks";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, expect, test } from "vitest";
import { App } from "../../App.tsx";
import { useApp } from "../../app/store.ts";
import type { ScannedModule } from "../live-data/types/ScannedModule.ts";
import type { ScanReport } from "../live-data/types/ScanReport.ts";
import type { ScanUpdate } from "../live-data/types/ScanUpdate.ts";
import { byUrgency, moduleStatus } from "./words.ts";

const first = useApp.getState();
beforeEach(() => useApp.setState(first, true));

/** Invented modules, only for tests. */
function module(m: Partial<ScannedModule> = {}): ScannedModule {
  return {
    name: null, ownName: null, partNumber: null, sendId: "760", replyId: "768", extAddr: null, list: "model",
    memory: "read", detail: null, codes: [], emission: [], count: 0, ...m,
  };
}
const ENGINE = module({
  name: "Engine", sendId: "7E0", replyId: "7E8", count: 1,
  codes: [{ code: "P0301-00", certain: false, raw: "030100", states: ["active", "confirmed"], status: "09" }],
});
const AIRBAG = module({ sendId: "737", replyId: "73F", memory: "needs_session" });
const report = (r: Partial<ScanReport> = {}): ScanReport => ({
  end: "complete", modules: [module(), ENGINE, AIRBAG], emissionRead: true, planned: 4,
  silent: [{ name: "Cluster", sendId: "7C6", extAddr: null, list: "model", problem: null }], ...r,
});

const calls: [string, Record<string, unknown>][] = [];
let finish: (r: ScanReport) => void;
let update: (u: ScanUpdate) => void;

function start(demo = false) {
  calls.length = 0;
  mockIPC((command, args) => {
    const a = args as Record<string, unknown>;
    calls.push([command, a]);
    if (command === "scan_start") {
      update = (u) => (a.channel as { onmessage: (u: ScanUpdate) => void }).onmessage(u);
      return new Promise<ScanReport>((done) => (finish = done));
    }
    if (command === "scan_save") return "/Documents/LKdiag/scan.html";
    return command === "live_update" ? { channels: {}, missing: [] } : null;
  });
  render(<App />);
  act(() => useApp.setState({
    screen: "scan", vehicle: { slug: "test-own", name: "Testmake Own", year: 2020, includeShared: false },
    connection: { state: "on", info: { adapter: "Test", demo, voltage: null, bus: "can11", bitrate: 500_000, standardPids: 1, limits: [] } },
  }));
}
const button = (name: string | RegExp) => screen.findByRole("button", { name });
const named = (c: string) => calls.filter(([name]) => name === c);

test("a scan shows modules as they answer, and those with codes first at the end", async () => {
  start();
  // Other models' addresses are a choice, never the default.
  expect((screen.getByRole("checkbox", { name: /other models of this make/ }) as HTMLInputElement).checked).toBe(false);
  fireEvent.click(await button("Start the scan"));
  expect(named("scan_start")[0]![1]).toMatchObject({ slug: "test-own", year: 2020, includeShared: false });
  act(() => update({ done: 1, total: 4, next: null, found: module() }));
  act(() => update({ done: 1, total: 4, next: "Engine (7E0)", found: null }));
  expect(screen.getByText(/1 of 4 addresses asked\. Now Engine \(7E0\)/)).toBeTruthy();
  expect(screen.getByText("No codes")).toBeTruthy();
  // Nothing else may use the adapter now.
  await act(async () => useApp.getState().setPace("fast"));
  expect(named("live_update")).toHaveLength(0);

  await act(async () => finish(report()));
  const titles = within(screen.getByRole("list", { name: "Modules" })).getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
  expect(titles).toEqual(["Engine", "Module 737", "Module 760"]);
  expect(screen.getByText("3 modules answered, 1 fault code")).toBeTruthy();
  expect(screen.getByText("Active now, Confirmed")).toBeTruthy();
  expect(screen.getByText("Check: 030100, status 09")).toBeTruthy();
  expect(screen.getByText("1 address without an answer")).toBeTruthy();
  expect(named("live_update")).toHaveLength(1);

  fireEvent.click(await button("Save report"));
  expect(await screen.findByText(/Saved: .*scan\.html/)).toBeTruthy();
});

test("an extended session needs one clear yes, and then the scan runs again", async () => {
  start();
  fireEvent.click(await button("Start the scan"));
  await act(async () => finish(report()));
  fireEvent.click(await button("Allow…"));
  expect(named("allow_sessions")).toHaveLength(0);
  await act(async () => fireEvent.click(await button("Allow for this connection")));
  expect(named("allow_sessions")).toEqual([["allow_sessions", { extended: true, advanced: false }]]);
  expect(named("scan_start")).toHaveLength(2);
});

test("a stopped scan says that it is not complete", async () => {
  start();
  fireEvent.click(await button("Start the scan"));
  fireEvent.click(await button("Stop"));
  expect(named("scan_stop")).toHaveLength(1);
  await act(async () => finish(report({ end: "stopped" })));
  expect(screen.getByText(/so this is not complete/)).toBeTruthy();
});

test("the demo never looks like a car without faults", async () => {
  start(true);
  fireEvent.click(await button("Start the scan"));
  await act(async () => finish(report({ modules: [module({ memory: "no_reply" })], silent: [] })));
  expect(screen.getByText(/This is a recording, not a car/)).toBeTruthy();
  expect(screen.queryByText("No codes")).toBeNull();
  expect(screen.getByText("1 module answered")).toBeTruthy();
});

test("a running log keeps the scan from starting", async () => {
  start();
  act(() => useApp.setState({ log: { id: 1, saved: 0, error: null, startedAt: Date.now() } }));
  expect((await button("Start the scan") as HTMLButtonElement).disabled).toBe(true);
});

test("only a memory that was read can have no codes", () => {
  expect(moduleStatus(module()).word).toBe("No codes");
  for (const memory of ["needs_session", "locked", "not_supported", "refused", "no_reply", "unclear"] as const) {
    expect(moduleStatus(module({ memory })).word).not.toBe("No codes");
  }
  expect(byUrgency([module(), AIRBAG, ENGINE]).map((m) => m.sendId)).toEqual(["7E0", "737", "760"]);
});
