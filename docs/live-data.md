# Live data

## Request engine (`crates/lkdiag-pid/src/engine`)

Every request passes one gate, `ReadRequest::new` in `allowlist.rs`. Adapters accept only an `OutFrame`, and an
`OutFrame` can be made only from a `ReadRequest` or as flow control. So no other part of the app can send anything else.

| Allowed | When |
|---|---|
| 01, 02, 09, 21, 22 with an identifier | always |
| `3E 00`, `3E 80` (tester present) | always |
| `10 01` (default session) | always |
| `10 03` (extended session) | after the user agrees, once per connection |
| `10 C0`, `10 92` (manufacturer sessions) | only with the vehicle's "Advanced" switch on |

The engine sends one request per module at a time, and asks several modules at once if the adapter can. Replies from
different modules stay separate, each with the CAN ID it came from.

- Long replies are put together per reply ID. If a frame is missing, the whole reply is dropped and counted.
- Flow control goes to the module that answered: 7E8 gets it at 7E0, 18DAF1xx at 18DAxxF1.
- "Still working" (`7F xx 78`) stretches the wait to 5 seconds at most.
- After three timeouts a request is asked every 10 seconds. Refusals 11, 12 and 31 end it. 33 is shown as locked.
- An open session gets `3E 80` every 2 seconds, and is closed with `10 01`, also when the connection ends.

## Adapters

| Adapter | State |
|---|---|
| Demo vehicle (`sim.rs`, `data/demo`) | replays recorded replies of one 2023 Ford F-150; its values are not live |
| ELM327 and STN/OBDLink (`crates/lkdiag-adapters`) | tested against two simulated adapters, **not yet with a real one** |

To try a real adapter without the app:

```sh
cargo run --release -p lkdiag-adapters --example check_adapter            # lists the ports
cargo run --release -p lkdiag-adapters --example check_adapter -- PORT
```

The driver tries each optional command when it connects, because many ELM327 copies lack commands they claim to have. If
extended addresses, 29-bit CAN or own flow control are missing, signals that need them are shown as unavailable.

## Not verified

- No real car and no real adapter yet.
- Modules with no reply ID in the source: an ELM327 then has to listen to the whole bus. On a busy bus this may end in
  `BUFFER FULL`. The app reports that; it does not guess a reply ID.
- Three module entries use an extended address other than BMW's and give no tester address (6C8/48, 750/2A). The driver
  then expects F1, which the source does not confirm.
- After sessions C0 and 92 the source lists other closing bytes (81, 00). Those are not allowed, so LKdiag sends `10 01`
  and relies on the module's own timeout if it refuses that.
- K-line (KWP2000) modules are not supported.
