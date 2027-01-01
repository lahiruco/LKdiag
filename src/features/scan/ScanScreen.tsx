import { useState } from "react";
import { SessionDialog } from "../../app/SessionDialog.tsx";
import { type Scan, scanning, useApp, vehicleTitle } from "../../app/store.ts";
import { Bar, Button, Check, Message, Status } from "../../ui/index.tsx";
import { type AppError, api, toAppError } from "../live-data/api.ts";
import type { FaultCode } from "../live-data/types/FaultCode.ts";
import type { ScannedModule } from "../live-data/types/ScannedModule.ts";
import css from "./scan.module.css";
import { STATE_TEXT, address, byUrgency, memoryText, moduleStatus, moduleTitle, plural } from "./words.ts";

const when = new Intl.DateTimeFormat("en-GB", { dateStyle: "medium", timeStyle: "short" });

export function ScanScreen() {
  const { scan, connection, vehicle, log, go, startScan, stopScan, sessions, allow } = useApp();
  const busy = useApp(scanning);
  const [wide, setWide] = useState(vehicle?.includeShared ?? false);
  const [ask, setAsk] = useState(false);
  const on = connection.state === "on";

  if (!scan && !on) {
    return (
      <Message title="Scan all systems" action={<Button primary onClick={() => go("start")}>Connect</Button>}>
        LKdiag looks for the control modules of the car and reads their fault codes. Connect first, with the ignition on.
      </Message>
    );
  }
  const locked = scan?.report?.modules.filter((m) => m.memory === "needs_session").length ?? 0;
  return (
    <>
      {locked > 0 && !sessions.extended && on && (
        <Bar action={<Button onClick={() => setAsk(true)}>Allow…</Button>}>
          {plural(locked, "module")} {locked === 1 ? "needs" : "need"} an extended diagnostic session to show fault codes.
        </Bar>
      )}
      {ask && (
        <SessionDialog onClose={() => setAsk(false)} onAllow={() => void allow({ ...sessions, extended: true }).then(() => startScan(wide))} />
      )}
      <section className={css.scan}>
        <header className={css.head}>
          <div>
            <h1>System scan</h1>
            <p>{scan ? `${scan.vehicle}, ${when.format(scan.startedAt)}` : vehicleTitle(vehicle)}</p>
          </div>
          {scan?.report && <SaveReport scan={scan} />}
          {busy ? <Button onClick={stopScan}>Stop</Button> : on && (
            <Button primary disabled={log !== null} title={log ? "Stop the log first" : undefined} onClick={() => void startScan(wide)}>
              {scan ? "Scan again" : "Start the scan"}
            </Button>
          )}
        </header>
        {on && !busy && (
          <div className={css.options}>
            {log && <p>A log is running. Stop it first, because a scan would leave a gap in it.</p>}
            {vehicle?.slug ? (
              <Check
                checked={wide} onChange={setWide}
                hint="Looks for more modules and takes longer. These addresses come from other models, so they are not confirmed for this one."
              >
                Also try the modules of other models of this make
              </Check>
            ) : (
              <p>Without a model, LKdiag asks only the standard addresses. Choose the vehicle first to find more modules.</p>
            )}
          </div>
        )}
        {scan ? <Result scan={scan} /> : (
          <p className={css.intro}>
            LKdiag asks each known address whether a module is there, and reads its fault codes. It clears nothing.
            Keep the ignition on and the car standing still. Live values wait until the scan ends.
          </p>
        )}
      </section>
    </>
  );
}

function SaveReport({ scan }: { scan: Scan }) {
  const [saved, setSaved] = useState<string | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const save = () => {
    setError(null);
    api.scanSave(scan.vehicle, when.format(scan.startedAt)).then(setSaved, (e) => setError(toAppError(e)));
  };
  return (
    <>
      {saved && <p className={css.saved} role="status">Saved: {saved}</p>}
      {error && <p className={css.saved} role="alert">{error.message}</p>}
      <Button onClick={save}>Save report</Button>
    </>
  );
}

function Result({ scan }: { scan: Scan }) {
  const { report, progress } = scan;
  const modules = report ? byUrgency(scan.modules) : scan.modules;
  const codes = modules.reduce((n, m) => n + m.count, 0);
  const unread = modules.filter((m) => m.memory !== "read").length;
  const unsure = modules.some((m) => m.codes.some((c) => !c.certain));
  return (
    <>
      {!report && (
        <div className={css.progress}>
          <progress aria-label="Scan" max={progress?.total ?? 1} value={progress?.done ?? 0} />
          <p>
            {progress ? `${progress.done} of ${progress.total} addresses asked.` : "Reading the standard codes…"}
            {progress?.next && ` Now ${progress.next}.`}
          </p>
        </div>
      )}
      {scan.demo && <p className={css.note}>This is a recording, not a car. It shows which modules answered then. It holds no fault codes, so none can be shown.</p>}
      {report?.end === "stopped" && <p className={css.note}>You stopped the scan, so this is not complete.</p>}
      {report?.end === "connection_lost" && <p className={css.note}>The connection was lost, so this is not complete.</p>}
      <p className={css.sum}>
        <strong>{plural(modules.length, "module")} answered{!scan.demo && `, ${plural(codes, "fault code")}`}</strong>
        {report && !scan.demo && unread > 0 && <span>{unread} could not be read</span>}
      </p>
      {report && !report.emissionRead && !scan.demo && <p className={css.note}>No module answered the standard request for emission-related codes.</p>}
      {report && modules.length === 0 && <p className={css.note}>Nothing answered. Check that the ignition is on and the plug sits firmly, then scan again.</p>}
      <ul className={css.list} aria-label="Modules">
        {modules.map((m) => <Module key={`${m.replyId} ${m.extAddr}`} module={m} demo={scan.demo} />)}
      </ul>
      {unsure && (
        <p className={css.foot}>
          A code marked “check” comes from a module that does not say it follows the SAE standard. The bytes beside it are what the maker’s documents may list.
        </p>
      )}
      {codes > 0 && <p className={css.foot}>LKdiag has no licensed list of code descriptions, so it shows none.</p>}
      {report && report.silent.length > 0 && (
        <details className={css.silent}>
          <summary>{report.silent.length === 1 ? "1 address" : `${report.silent.length} addresses`} without an answer</summary>
          <p>Not fitted, asleep, or at another address. LKdiag cannot tell which.</p>
          <ul>
            {report.silent.map((s) => (
              <li key={address(s)}>{s.name ? `${s.name} ` : ""}{address(s)}{s.problem && <small> {s.problem}</small>}</li>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

function Module({ module: m, demo }: { module: ScannedModule; demo: boolean }) {
  const text = demo ? null : memoryText(m);
  return (
    <li>
      <div className={css.module}>
        <h2>{moduleTitle(m)}</h2>
        <small>
          {address(m)}, answers on {m.replyId}
          {m.ownName && `. It calls itself ${m.ownName}`}
          {m.partNumber && `. Part number ${m.partNumber}`}
          {m.list === "make_shared" && ". Known from other models"}
        </small>
        {demo ? <Status tone="idle" word="Answered" /> : <Status {...moduleStatus(m)} />}
      </div>
      {(text || m.detail) && <p>{text} {m.detail}</p>}
      <Codes title={m.emission.length > 0 ? "From the module’s own memory" : null} codes={m.codes} />
      <Codes title="Emission-related, from standard OBD-II" codes={m.emission} />
    </li>
  );
}

function Codes({ title, codes }: { title: string | null; codes: FaultCode[] }) {
  if (codes.length === 0) return null;
  return (
    <>
      {title && <h3>{title}</h3>}
      <ul className={css.codes}>
        {codes.map((c) => (
          <li key={c.raw}>
            <strong>{c.code}</strong>
            <span>{c.states.length > 0 ? c.states.map((s) => STATE_TEXT[s]).join(", ") : "Listed"}</span>
            <small>{!c.certain && "Check: "}{c.raw}{c.status && `, status ${c.status}`}</small>
          </li>
        ))}
      </ul>
    </>
  );
}
