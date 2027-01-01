import { Button, Dialog } from "../ui/index.tsx";

/** One clear question before a module is put into another session. */
export function SessionDialog({ onClose, onAllow }: { onClose: () => void; onAllow: () => void }) {
  return (
    <Dialog
      title="Allow extended diagnostic sessions?" onClose={onClose}
      actions={
        <>
          <Button onClick={onClose}>Not now</Button>
          <Button primary onClick={() => { onClose(); onAllow(); }}>Allow for this connection</Button>
        </>
      }
    >
      <p>Some modules answer only in this session. LKdiag still only reads, and ends the session when it is done or you disconnect.</p>
      <p>Do this with the car standing still. Some modules may pause normal functions during such a session.</p>
    </Dialog>
  );
}
