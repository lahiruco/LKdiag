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

## Polling (`crates/lkdiag-pid/src/live`)

- Signals that come in one reply share one request. Each starts from the interval the catalogue suggests. Fast halves it,
  Slow makes it four times longer. Nothing is asked more than 10 times per second.
- If the adapter cannot keep up, all intervals grow by the same factor (`stretch`). The rate on screen is measured.
- A request without a usable reply gives an empty sample with the reason. An old value is never repeated.
- Standard values are asked from the module that says it has them. What the car does not list is not asked.
- If the catalogue gives no reply ID and several modules answer, the one with data and the lowest ID is used. Its ID is
  shown, logged and remembered for that vehicle.
- Each DID is asked on its own. Asking several in one request is allowed by the gate but not built.

## Logs (`crates/lkdiag-pid/src/store`)

Logs and watchlists are in `~/Library/Application Support/com.lahiruco.lkdiag/lkdiag.sqlite`. Each log keeps the full
definitions it used. If LKdiag closes during a log, the log is closed at its last saved value at the next start; at most
the last half second is lost. A VIN is never read or stored.

Exports go to `Documents/LKdiag` as CSV with a JSON file beside it. In the wide layout, values with a text label show the
label. Times are UTC.

## Screens (`src`)

- Samples stay outside React (`features/live/buffer.ts`), ten minutes per signal. Only rows whose signal changed render.
- Charts use uPlot. Signals with the same unit share a chart. A chart draws at most the lowest and highest sample of every
  two pixels, so short peaks stay visible, and charts take turns so that none holds up a frame. A failed reading is a gap.
- The alert colour needs a limit that the user has set. A gauge uses the user's limits, else the declared range if it is
  realistic for the unit, else the range seen so far. The source of the scale is always named.

Measured on 1 January 2027 with the release build on a Linux server without a graphics card, **not on a Mac**: eight graphs
with 15 updates per second each ran at 81, 73 and 70 frames per second for the 30 s, 2 min and 10 min windows (slowest 1%:
20 to 28 ms per frame). The longest list, Renault Captur, scrolled with no frame over 19 ms and no empty rows.

## Adapters

| Adapter | State |
|---|---|
| Demo vehicle (`sim.rs`, `data/demo`) | replays recorded replies of one 2023 Ford F-150, each for 15 seconds; its values are not live |
| ELM327 and STN/OBDLink (`crates/lkdiag-adapters`) | tested against two simulated adapters, **not yet with a real one** |

To try a real adapter without the app:

```sh
cargo run --release -p lkdiag-adapters --example check_adapter            # lists the ports
cargo run --release -p lkdiag-adapters --example check_adapter -- PORT
```

The driver tries each optional command when it connects, because many ELM327 copies lack commands they claim to have. If
extended addresses, 29-bit CAN or own flow control are missing, signals that need them are shown as unavailable.

## Not verified

- No real car and no real adapter yet. The plan for it is in [first-car-test.md](first-car-test.md).
- The app has not been used on a Mac yet. GitHub's Intel Mac builds it and runs the tests; the screens were looked at on Linux,
  which uses another build of WebKit. Frame rate and memory on a Mac are not measured.
- Bluetooth adapters are expected to work as serial ports. Not tried.
- Modules with no reply ID in the source: an ELM327 then has to listen to the whole bus. On a busy bus this may end in
  `BUFFER FULL`. The app reports that; it does not guess a reply ID.
- Three module entries use an extended address other than BMW's and give no tester address (6C8/48, 750/2A). The driver
  then expects F1, which the source does not confirm.
- After sessions C0 and 92 the source lists other closing bytes (81, 00). Those are not allowed, so LKdiag sends `10 01`
  and relies on the module's own timeout if it refuses that.
- K-line (KWP2000) modules are not supported.
