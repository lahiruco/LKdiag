import { api } from "../features/live-data/api.ts";
import { Button, Check, Dialog, Segments } from "../ui/index.tsx";
import css from "../App.module.css";
import { useLoad } from "./hooks.ts";
import { useApp } from "./store.ts";

export function SettingsDialog({ onClose }: { onClose: () => void }) {
  const { pace, setPace, sessions, allow, connection, vehicle } = useApp();
  const info = useLoad("info", api.catalogueInfo);
  const on = connection.state === "on";
  return (
    <Dialog title="Settings" onClose={onClose} actions={<Button primary onClick={onClose}>Done</Button>}>
      <h3>Reading pace</h3>
      <p>Fast asks twice as often, Slow four times less often. A slow adapter sets its own limit.</p>
      <div>
        <Segments label="Reading pace" value={pace} onChange={setPace} options={[["fast", "Fast"], ["normal", "Normal"], ["slow", "Slow"]]} />
      </div>

      <h3>Advanced{vehicle ? `: ${vehicle.name}` : ""}</h3>
      <Check
        checked={sessions.advanced} disabled={!on}
        onChange={(advanced) => void allow({ ...sessions, advanced })}
        hint={
          on
            ? "Some values can only be read in a special session of the maker (C0 or 92). LKdiag still only reads. It ends the session when you disconnect or switch this off."
            : "Connect first. This counts for one connection and one vehicle."
        }
      >
        Allow manufacturer sessions
      </Check>

      <h3>PID catalogue</h3>
      {info.state === "ready" && (
        <div className={css.credit}>
          <p>Version {info.data.catalogueVersion}, {info.data.signals.toLocaleString("en")} signals.</p>
          <p>{info.data.attribution}</p>
          <p>The data was changed: files combined, addresses written in full, corrections added.</p>
        </div>
      )}
    </Dialog>
  );
}
