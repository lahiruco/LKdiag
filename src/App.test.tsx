import { cleanup, render, screen } from "@testing-library/react";
import { mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test } from "vitest";
import { App } from "./App.tsx";

afterEach(cleanup);

test("shows the catalogue and its credit", async () => {
  mockIPC(() => ({
    catalogueVersion: "2027.01.01", signals: 27296, modelsWithData: 637, makes: 80, attribution: "From the OBDb.",
  }));
  render(<App />);
  expect(await screen.findByText(/27,296 signals/)).toBeTruthy();
  expect(screen.getByText(/From the OBDb\./)).toBeTruthy();
});

test("explains a catalogue that does not open", async () => {
  mockIPC(() => Promise.reject({ code: "catalogue_missing", message: "The PID catalogue was not found." }));
  render(<App />);
  expect((await screen.findByRole("alert")).textContent).toContain("was not found");
});
