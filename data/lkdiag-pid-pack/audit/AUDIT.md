# Data audit, 1 January 2027

Source: 704 OBDb files (1 standard list, 637 model lists, 62 shared make lists, 4 year-specific lists). Every row below is in `quality_flags.csv`.

## Errors: do not poll without a correction

| Rule | Count | What was found |
| --- | --- | --- |
| `IMPOSSIBLE_POSITION` | 4 | Toyota/Lexus service 21 identifiers C1 and C2 at module 7E2 place a value millions of bytes into the reply. An ISO-TP reply holds at most 4,095 bytes. Affects several hybrid lists. |
| `FORMULA_OUTSIDE_RANGE` | 1 | Standard PID 5D, fuel injection timing. The source uses an offset of -38665. SAE J1979 uses -210. **Corrected** in `signal_override`. |

The first version of this audit also listed 4 `CONFLICT_IN_VEHICLE` errors on the MG EHS, MG3 and MG4. They were false alarms. The clashing definitions expect replies from different modules (for example 7EC and 7ED), so both can be right. The build tool now compares reply IDs too. The rule stays active for real conflicts.

## Warnings: usable, but check

| Rule | Count | Meaning |
| --- | --- | --- |
| `CONFLICT_BETWEEN_MODELS` | 1,486 | Sister models of one make give different scales for the same bits. Examples: Audi 120F clutch temperature differs 10 times; Hyundai E002 injection duration is ms in most lists and s in others; Acura 7028 outside temperature is °C in some and °F in others. Some are real generation differences, some are mistakes. |
| `CONFLICT_IN_SHARED_LIST` | 1,172 | The same problem inside a combined make list. |
| `UNKNOWN_UNIT` | 747 | The source marks the unit as unknown. |
| `FUNCTIONAL_ADDRESS` | 350 | Sent to the broadcast ID 7DF, so several modules may answer. |
| `RANGE_UNREACHABLE` | 142 | The declared maximum is higher than the formula can reach. Includes PIDs 32 and 54, where the range is in Pa but the value in kPa. Those two ranges are **corrected**. |
| `DIFFERS_FROM_SAE_MIRROR` | 20 | A DID F4xx repeats a standard PID but with a different physical scale. |
| `EMPTY_RANGE` | 4 | Minimum is not below maximum. |

## Information

| Rule | Count | Meaning |
| --- | --- | --- |
| `NO_REPLY_ID` | 2,185 signals | The source gives no reply ID. |
| `NEEDS_SESSION` | 1,524 signals | Needs diagnostic session 03, C0, 92 or 01. |
| `DUPLICATE_SOURCE_ID` | 288 | One source name is used twice in a list, usually for different years or modules. |

## Duplicates

296,867 vehicle entries reduce to 27,296 distinct signals and 11,060 distinct requests. Identical definitions are stored once and linked. Nothing was deleted.

## Missing

- 170 models exist in the source without any readings. They are in `vehicle` with `has_signals = 0`.
- 111,433 of 205,750 model entries have no recorded answer from that model. All 89,983 shared entries are unconfirmed.
- No J1939 PGNs or SPNs, no trouble-code texts, no normal operating limits and no freeze-frame definitions.
- Support masks (PIDs 00, 20, 40 and so on) are not readings and are not listed.

## How the formulas were tested

- 73,110 values from 39,229 recorded replies of 28 models were decoded with the Rust reference. None was wrong. Two replies were rejected because frames are missing.
- This proves that the decoder reads the definitions as their authors meant them. It does not prove that every definition is right on every car.
- Standard formulas for PIDs 0C, 05, 0E, 10, 42, 5D and 32 were also checked against values worked out from SAE J1979.

## Limits of this audit

- Most signals have no recorded reply in the test set, so wrong formulas outside the 28 models can remain unnoticed.
- The label order of `yesno` and `onoff` units is inferred from their names. It agrees with the readiness bits of PID 01.
- Nothing was tested on a car for this pack.
