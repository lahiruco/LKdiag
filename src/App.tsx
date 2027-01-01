import { Circle, Settings, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import css from "./App.module.css";
import { ErrorBoundary } from "./app/ErrorBoundary.tsx";
import { SettingsDialog } from "./app/SettingsDialog.tsx";
import { useLoad } from "./app/hooks.ts";
import { type Screen, scanning, useApp, vehicleTitle } from "./app/store.ts";
import { formatDuration } from "./features/live/format.ts";
import { LiveBoard } from "./features/live/LiveBoard.tsx";
import { api } from "./features/live-data/api.ts";
import { LogsScreen } from "./features/logs/LogsScreen.tsx";
import { ScanScreen } from "./features/scan/ScanScreen.tsx";
import { SignalBrowser } from "./features/signals/SignalBrowser.tsx";
import { StartScreen } from "./features/vehicle/StartScreen.tsx";
import { Bar, Button, Field, Message, Status } from "./ui/index.tsx";

const TABS: [Screen, string][] = [["start", "Vehicle"], ["scan", "Scan"], ["signals", "Signals"], ["live", "Live"], ["logs", "Logs"]];

export function App() {
  const info = useLoad("info", api.catalogueInfo);
  const { screen, error, notice, dismiss } = useApp();
  return (
    <div className={css.window}>
      <div className={css.panel}>
        <TopBar />
        {error && <Bar alert action={<Button onClick={dismiss}>Close</Button>}>{error.message}</Bar>}
        {notice && !error && <Bar action={<Button onClick={dismiss}>Close</Button>}>{notice}</Bar>}
        <main className={css.main} key={screen}>
          <ErrorBoundary>
          {info.state === "failed" ? (
            <Message alert title="The PID catalogue did not open">
              {info.error.message} Reinstall LKdiag if this keeps happening.
            </Message>
          ) : (
            <>
              {screen === "start" && <StartScreen />}
              {screen === "scan" && <ScanScreen />}
              {screen === "signals" && <SignalBrowser />}
              {screen === "live" && <LiveBoard />}
              {screen === "logs" && <LogsScreen />}
            </>
          )}
          </ErrorBoundary>
        </main>
      </div>
    </div>
  );
}

function TopBar() {
  const { screen, go, vehicle, selected, search, setSearch } = useApp();
  const [settings, setSettings] = useState(false);
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        box.current?.focus();
        box.current?.select();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);
  const label = (s: Screen, text: string) => {
    if (s === "start" && vehicle) return vehicleTitle(vehicle);
    return s === "live" && selected.length > 0 ? `${text} (${selected.length})` : text;
  };
  return (
    <header className={css.top}>
      <nav aria-label="Main">
        {TABS.map(([s, text]) => (
          <button key={s} type="button" className={css.tab} aria-current={s === screen ? "page" : undefined} onClick={() => go(s)}>
            {label(s, text)}
          </button>
        ))}
      </nav>
      <Field
        ref={box} type="search" className={css.search} placeholder="Search signals" aria-label="Search signals"
        value={search} onChange={(e) => setSearch(e.target.value)}
      />
      <ConnectionState />
      <LogButton />
      <Button icon aria-label="Settings" onClick={() => setSettings(true)}>
        <Settings size={18} aria-hidden />
      </Button>
      {settings && <SettingsDialog onClose={() => setSettings(false)} />}
    </header>
  );
}

function ConnectionState() {
  const connection = useApp((s) => s.connection);
  const [voltage, setVoltage] = useState<number | null>(null);
  const on = connection.state === "on";
  useEffect(() => {
    if (!on) return;
    setVoltage(connection.info.voltage);
    // Reading it takes the adapter away from the signals for a moment, so not often.
    const timer = setInterval(() => {
      // During a scan the adapter is busy, and the question would only wait.
      if (!scanning(useApp.getState())) void api.voltage().then(setVoltage, () => setVoltage(null));
    }, 30_000);
    return () => clearInterval(timer);
  }, [on]);
  if (!on) {
    const view = {
      off: { tone: "idle", word: "Not connected" },
      connecting: { tone: "idle", word: "Connecting…" },
      lost: { tone: "alert", word: "Connection lost" },
    } as const;
    return <Status {...view[connection.state]} />;
  }
  const { demo, adapter } = connection.info;
  const text = `${demo ? "Recorded, not live" : adapter}${voltage === null ? "" : `, ${voltage.toFixed(1)} V`}`;
  return (
    <div className={css.connection}>
      <Status tone={demo ? "warn" : "ok"} word={demo ? "Demo vehicle" : "Connected"} />
      <small title={text}>{text}</small>
    </div>
  );
}

function LogButton() {
  const { log, startLog, stopLog, connection, selected } = useApp();
  const busy = useApp(scanning);
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!log) return;
    setNow(Date.now());
    const timer = setInterval(() => {
      setNow(Date.now());
      void api.logStatus().then((s) => {
        if (s?.error) void useApp.getState().stopLog();
      }, () => {});
    }, 1000);
    return () => clearInterval(timer);
  }, [log]);
  if (log) {
    return (
      <Button onClick={() => void stopLog()} aria-label="Stop the log">
        <Square size={14} aria-hidden />
        <span className={css.recording}>{formatDuration(now - log.startedAt)}</span>
      </Button>
    );
  }
  const ready = connection.state === "on" && selected.length > 0 && !busy;
  return (
    <Button disabled={!ready} title={ready ? undefined : busy ? "A system scan is running" : "Connect and choose signals first"} onClick={() => void startLog()}>
      <Circle size={14} aria-hidden /> Log
    </Button>
  );
}
