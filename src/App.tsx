import { useEffect, useState } from "react";
import styles from "./App.module.css";
import { type AppError, api, toAppError } from "./features/live-data/api.ts";
import type { CatalogueInfo } from "./features/live-data/types/CatalogueInfo.ts";

const n = new Intl.NumberFormat("en");

/** First window: proves that the app and its catalogue work. The real screens come in Phase 4. */
export function App() {
  const [info, setInfo] = useState<CatalogueInfo>();
  const [error, setError] = useState<AppError>();
  useEffect(() => {
    api.catalogueInfo().then(setInfo, (e) => setError(toAppError(e)));
  }, []);

  return (
    <main className={styles.panel}>
      <h1>LKdiag</h1>
      {error && (
        <p role="alert" className={styles.error}>
          The PID catalogue did not open. {error.message} Reinstall LKdiag if this keeps happening.
        </p>
      )}
      {!info && !error && <p>Opening the PID catalogue…</p>}
      {info && (
        <>
          <p>
            The PID catalogue is ready: {n.format(info.signals)} signals, {n.format(info.modelsWithData)} models with
            their own list, {n.format(info.makes)} makes.
          </p>
          <footer>
            <p>Catalogue version {info.catalogueVersion}</p>
            <p>
              {info.attribution} The data was changed: files combined, addresses written in full, corrections added.
            </p>
          </footer>
        </>
      )}
    </main>
  );
}
