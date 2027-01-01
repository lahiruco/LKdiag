# Heavy duty (J1939)

Trucks are not supported yet. This file says what is ready, what has to be built, and what to watch for.

## Ready now

| Part | Where |
|---|---|
| Message ID parser, both ways, with tests | `crates/lkdiag-pid/src/j1939.rs` |
| `SignalSource` (`Obd`, `Uds`, `Kwp`, `J1939`). Only asked signals enter the schedule | `crates/lkdiag-pid/src/live/mod.rs` |
| Empty tables `j1939_pgn` and `j1939_spn` | `data/lkdiag-pid-pack/db/schema.sql` |
| "Heavy duty: no definitions installed", shown while `j1939_spn` is empty | vehicle picker |

LKdiag contains no SPN and no parameter layout. They must come from a file that the owner of LKdiag supplies.

## Where the facts below come from

Marked **[S]**: read in a public source on 1 January 2027 (links at the end). Everything else is general knowledge of J1939
and **must be checked against the SAE standard named beside it before any code depends on it**.

## Listening instead of asking

Most J1939 values are sent by the vehicle on its own, each group at its own rate. So a J1939 signal:

- is subscribed to by group number and source address, and never enters the polling schedule;
- shows the rate at which it really arrives, and becomes "No reply" when its group stops coming;
- must be taken from one source address. Two modules can send the same group, and they must not be mixed.

The `Transport` trait already delivers received frames. It needs one addition: a listen-only mode with a filter, which
the adapter must confirm. In that mode the CAN chip should not even acknowledge frames.

An ELM327 can only monitor through its serial line, which is likely too slow for a full 250 kbit/s bus. Plan for an
adapter that passes raw CAN frames. A chosen list of groups may work on an ELM327; this has to be measured.

Some groups are sent only on request, with PGN 59904 and the wanted group in three bytes, lowest byte first **[S]**. That
means sending, so it needs its own gate beside `ReadRequest`, with a list of allowed groups. It must not be added to the
existing gate.

## Messages longer than 8 bytes (SAE J1939-21)

- TP.CM is PGN 60416 (EC00) and TP.DT is PGN 60160 (EB00) **[S]**. A data packet is one counter byte and seven data bytes,
  at most 255 packets, so 1,785 bytes **[S]**.
- **BAM**, control byte 20 hex **[S]**, sends to everyone without any answer. LKdiag can put it together by listening. Packets
  come about 50 to 200 ms apart, so a long message takes seconds. Drop the whole message when a packet is missing.
- **RTS/CTS** is a transfer between two addresses. LKdiag can follow one that others make. To receive one itself it would
  have to claim an address and send CTS. That is a later decision, not part of listening.
- One sender has at most one BAM open at a time. Keep transfers apart by source and destination address.

This is a new module beside `engine/isotp.rs`. The two protocols share nothing but the idea.

## Trouble codes: DM1 and DM2 (SAE J1939-73)

- DM1, active codes: PGN 65226, sent on its own about once per second. With more than one code it comes as BAM.
- DM2, earlier codes: PGN 65227, only on request.
- After two bytes of lamp states, each code is four bytes: SPN (19 bits), FMI (5 bits), conversion bit, count (7 bits). Old
  modules order the SPN bits differently, which the conversion bit marks. Show such a code as raw bytes, not as a guess.

LKdiag reads live data only, by decision. DM1 and DM2 need a new decision first. Clearing them (DM3, DM11) stays out.

## Values that are not values (SAE J1939-71)

| Size | Error | Not available |
|---|---|---|
| 2 bits | `10` **[S]** | `11` **[S]** |
| 1 byte | `FE` **[S]** | `FF` **[S]** |
| 2 bytes | `FE00` to `FEFF` **[S]** | `FF00` to `FFFF` **[S]** |
| 4 bytes | `FE000000` to `FEFFFFFF` | `FF000000` to `FFFFFFFF` |

`FB` to `FD` in the highest byte are also not measurements, so numbers end at `FA`, `FAFF` and `FAFFFFFF`. Values longer than
one byte come lowest byte first. Bits are numbered from 1, and bit 1 is the lowest, unlike the catalogue's bit numbers.

Check these ranges **before** scaling. Otherwise a missing coolant sensor becomes a hot engine. They need two new kinds of
quality, "not available" and "sensor error"; the existing `no_data` would hide the difference.

## Speed and plug

- 250 kbit/s is the usual speed; newer vehicles use 500 kbit/s **[S]**. An active adapter at the wrong speed disturbs the
  bus. So find the speed in listen-only mode first, and never try speeds while sending.
- On the round 9-pin plug (SAE J1939-13), C is CAN high and D is CAN low. A second network may be on F/G or H/J **[S]**.
  A is ground and B is battery plus. Some makers use the same plug with other pins: on Caterpillar's, A is power, B is ground, and CAN is on F and G **[S]**.
  Check the pins before the first connection.
- Green sockets mark 500 kbit/s, and black 250 kbit/s plugs do not fit them. Green plugs fit black sockets **[S]**.
- **24 V:** many trucks have a 24 V system, which goes above 28 V while charging and higher for short moments. Many cheap
  ELM327 adapters are made for 12 V only and can be destroyed, or damage the bus. Use only an adapter whose maker states
  24 V vehicles. LKdiag must ask for this before it offers to connect, because it cannot measure it beforehand.

## Importer for definitions (design only)

Input: a DBC file, or a licensed copy of the SAE J1939 Digital Annex, which is a spreadsheet **[S]**. The user supplies it.

1. **Separate database.** The import goes into `heavy_duty.sqlite` in the user's Application Support folder, with the same
   two tables and a `data_source` row with file name, hash, date and the licence text that the user enters. It never
   goes into `pid_catalogue.sqlite`, which is CC BY-SA 4.0, and never into the repository or the app bundle.
2. **DBC.** Take messages with a 29-bit ID (the top bit in the file's ID marks them). Use `J1939Id::parse` for the group.
   Take start bit, length, byte order, sign, factor, offset, limits, unit and text values. The SPN number comes from the
   `SPN` attribute; without it the import says so and uses no number. Multiplexed signals are listed as skipped.
3. **Digital Annex.** The user confirms which columns mean what on a first screen, because the layout may change between
   editions. Rows with a variable length or position are listed as skipped.
4. **Checks**, as for the catalogue: length 1 to 64 bits, factor not 0, inside the message, no overlap, no duplicate. Bad rows
   are reported, never repaired.
5. **Status.** Everything imported is "unconfirmed" until a recording from a real vehicle supports it.
6. **Schema.** `j1939_spn` lacks byte order and sign, and has no table for text values. Add these first.

Tests need a small DBC file with invented names and numbers.

## Sources

- [CSS Electronics: J1939 explained](https://www.csselectronics.com/screen/page/simple-intro-j1939-explained/language/en)
- [AUTOSAR: SAE J1939 transport layer](https://www.autosar.org/fileadmin/standards/R25-11/CP/AUTOSAR_CP_SWS_SAEJ1939TransportLayer.pdf)
- [Scania: CAN communication specification for FMS](https://bodybuilder.scania.com/content/dam/bodybuilder/local-page/thailand/CAN_Communication_Specification_for_FMS.PDF)
- [Diesel Laptops: green 9-pin connectors](https://www.diesellaptops.com/blogs/news/the-new-green-9-pin-j1939-connectors-explained)
