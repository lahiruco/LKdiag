import { useState } from "react";
import { useLoad } from "../../app/hooks.ts";
import { useApp } from "../../app/store.ts";
import { Button, Check, Failed, Field, Message } from "../../ui/index.tsx";
import ui from "../../ui/ui.module.css";
import { api } from "../live-data/api.ts";
import type { Vehicle } from "../live-data/types/Vehicle.ts";
import css from "./start.module.css";
import { vehicleHint, vehicleText } from "./state.ts";

export function StartScreen() {
  return (
    <div className={css.start}>
      <ConnectPanel />
      <VehiclePicker />
    </div>
  );
}

function ConnectPanel() {
  const { connection, connect, disconnect, go } = useApp();
  const ports = useLoad(`ports ${connection.state}`, api.listPorts);
  if (connection.state === "on") {
    const i = connection.info;
    return (
      <section className={css.connect}>
        <h2>{i.demo ? "Demo vehicle" : "Connected"}</h2>
        <p className={css.hint}>
          {i.demo ? "You see recorded replies of a real car. They are not live." : "LKdiag only reads. It changes nothing in the car."}
        </p>
        <dl className={css.facts}>
          <div><dt>Adapter</dt><dd>{i.adapter}</dd></div>
          {i.voltage !== null && <div><dt>Battery</dt><dd>{i.voltage.toFixed(1)} V</dd></div>}
          <div>
            <dt>Vehicle network</dt>
            <dd>{i.bus === null ? "No module answered" : `CAN ${i.bus === "can11" ? "11-bit" : "29-bit"}${i.bitrate ? `, ${i.bitrate / 1000} kbit/s` : ""}`}</dd>
          </div>
          <div><dt>Standard values</dt><dd>{i.standardPids}</dd></div>
          {i.limits.length > 0 && <div><dt>Adapter lacks</dt><dd>{i.limits.join(", ")}</dd></div>}
        </dl>
        {i.bus === null && <p className={css.hint}>Switch the ignition on, then connect again. Some cars answer only on their own addresses, so you can also go on.</p>}
        <div className={css.ports}>
          <Button primary onClick={() => go("scan")}>Scan all systems</Button>
          <Button onClick={() => go("signals")}>Choose signals</Button>
          <Button onClick={() => void disconnect()}>Disconnect</Button>
        </div>
      </section>
    );
  }
  const busy = connection.state === "connecting";
  return (
    <section className={css.connect}>
      <h2>{busy ? "Connecting…" : "Connect"}</h2>
      <p className={css.hint}>
        {connection.state === "lost"
          ? `${connection.reason} Check the plug and the cable, then connect again.`
          : busy
            ? "LKdiag looks for the adapter and asks the car what it supports. This can take some seconds."
            : "Plug in the ELM327 or OBDLink adapter and switch the ignition on."}
      </p>
      {ports.state === "failed" && <Failed what="The ports could not be listed" error={ports.error} again={ports.again} />}
      {ports.state === "ready" && (
        <div className={css.ports}>
          {ports.data.map((p) => (
            <Button key={p.path} disabled={busy} onClick={() => void connect({ kind: "serial", path: p.path })}>
              {p.product ?? "Serial port"}
              <small>{p.path}</small>
            </Button>
          ))}
          {ports.data.length === 0 && <p className={css.hint}>No adapter found. Plug it in, or pair it in the Bluetooth settings of macOS.</p>}
          <Button disabled={busy} onClick={ports.again}>Look again</Button>
        </div>
      )}
      <h2>Without a car</h2>
      <p className={css.hint}>The demo vehicle plays recorded replies of a 2023 Ford F-150.</p>
      <Button disabled={busy} onClick={() => void connect({ kind: "demo" })}>Use the demo vehicle</Button>
    </section>
  );
}

const THIS_YEAR = new Date().getFullYear();
const YEARS = Array.from({ length: THIS_YEAR + 1 - 1996 + 1 }, (_, i) => THIS_YEAR + 1 - i);

function VehiclePicker() {
  const { vehicle, chooseVehicle, go, connection } = useApp();
  const makes = useLoad("makes", api.listMakes);
  const info = useLoad("info", api.catalogueInfo);
  const [make, setMake] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const models = useLoad(`models ${make}`, () => (make ? api.listVehicles(make) : Promise.resolve([])));
  const [model, setModel] = useState<Vehicle | null>(null);
  const [year, setYear] = useState<number | null>(vehicle?.year ?? null);
  const [shared, setShared] = useState(false);
  // The demo's replies belong to one model. Another choice would show its list with no answers.
  const fixed = connection.state === "on" && connection.info.demo;

  if (makes.state === "failed") return <Failed what="The makes could not be listed" error={makes.error} again={makes.again} />;
  const makeName = makes.state === "ready" ? (makes.data.find((m) => m.slug === make)?.name ?? "") : "";
  const wanted = filter.trim().toLowerCase();
  const pick = (m: Vehicle) => {
    setModel(m);
    setShared(m.state === "shared_only");
  };
  const use = (v: Vehicle | null) => {
    chooseVehicle(
      v
        ? { slug: v.slug, name: `${makeName} ${v.name}`, year, includeShared: shared && v.hasSharedList }
        : { slug: null, name: "Standard OBD-II", year: null, includeShared: false },
    );
    go("signals");
  };
  return (
    <section className={css.vehicle}>
      <h2>Vehicle</h2>
      <p className={css.hint}>
        {fixed ? "The demo belongs to its own model. Disconnect to choose another vehicle." : "Choose the make, the model and the year."}
      </p>
      <div className={css.columns}>
        <div className={css.column}>
          <Field placeholder="Find a make" aria-label="Find a make" value={filter} onChange={(e) => setFilter(e.target.value)} />
          <ul className={css.list} aria-label="Makes">
            {makes.state === "ready" && makes.data.filter((m) => m.name.toLowerCase().includes(wanted)).map((m) => (
              <li key={m.slug}>
                <button type="button" aria-pressed={m.slug === make} disabled={fixed} onClick={() => { setMake(m.slug); setModel(null); }}>
                  {m.name}
                </button>
              </li>
            ))}
          </ul>
          {info.state === "ready" && info.data.heavyDuty === 0 && <p className={css.heavy}>Heavy duty: no definitions installed</p>}
        </div>
        <div className={css.column}>
          {!make && (
            <Message title={vehicle ? vehicle.name : "No vehicle yet"} action={!fixed && <Button onClick={() => use(null)}>Use standard OBD-II only</Button>}>
              {vehicle ? "This vehicle is chosen. Pick a make to change it." : "Pick a make on the left. Without a model, LKdiag can read the standard values that most cars since 2008 have."}
            </Message>
          )}
          {models.state === "failed" && <Failed what="The models could not be listed" error={models.error} again={models.again} />}
          {make && models.state === "ready" && (
            <ul className={css.list} aria-label="Models">
              {models.data.map((m) => (
                <li key={m.slug}>
                  <button type="button" aria-pressed={m.slug === model?.slug} onClick={() => pick(m)}>
                    {m.name}
                    <small>{vehicleText(m)}</small>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
      {model && !fixed && (
        <div className={css.chosen}>
          <p>
            {model.name}
            <small>{vehicleHint(model)}</small>
          </p>
          {model.hasSharedList && <Check checked={shared} onChange={setShared}>Try shared list</Check>}
          <select
            className={`${ui.field} ${css.year}`} aria-label="Model year" value={year ?? ""}
            onChange={(e) => setYear(e.target.value ? Number(e.target.value) : null)}
          >
            <option value="">Any year</option>
            {YEARS.map((y) => <option key={y}>{y}</option>)}
          </select>
          <Button primary onClick={() => use(model)}>
            {model.state === "no_data" || (model.state === "shared_only" && !shared) ? "Use standard OBD-II" : "Show signals"}
          </Button>
        </div>
      )}
    </section>
  );
}
