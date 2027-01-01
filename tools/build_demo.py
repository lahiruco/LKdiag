#!/usr/bin/env python3
"""Writes data/demo/demo-vehicle.json: every recorded reply of one car, taken unchanged from the PID pack.

Usage: python3 tools/build_demo.py [--check]
"""
import json
import pathlib
import re
import sys

VEHICLE, YEAR = "ford-f-150", "2023"
ROOT = pathlib.Path(__file__).resolve().parent.parent
PACK = ROOT / "data/lkdiag-pid-pack"
OUT = ROOT / "data/demo/demo-vehicle.json"
VIN = re.compile(rb"[A-HJ-NPR-Z0-9]{11,}")


def frames(reply, id_len):
    out = []
    for line in reply.splitlines():
        line = re.sub(r"\s", "", line)
        # Whole frames only: an ID and one to eight bytes.
        if re.fullmatch(r"[0-9A-Fa-f]+", line) and id_len < len(line) <= id_len + 16 and (len(line) - id_len) % 2 == 0:
            out.append(line.upper())
    return out


def build():
    replies = []
    for line in (PACK / "tests/golden_vectors.jsonl").read_text().splitlines():
        v = json.loads(line)
        if (v["vehicle"], v["year"]) != (VEHICLE, YEAR):
            continue
        got = frames(v["reply"], 8 if v["transport"] == "can29" else 3)
        # Without the length and sequence bytes, text spread over several frames reads in one piece.
        text = b""
        for f in got:
            data = bytes.fromhex(f[8 if v["transport"] == "can29" else 3:])
            text += data[2 if data[0] >> 4 == 1 else 1:]
        if v["service"] == "09" or v["identifier"] == "F190" or VIN.search(text):
            sys.exit(f"may hold a vehicle number, not shipped: {v['source_command']}")
        if got:
            replies.append({k: v[k] for k in ("transport", "tx", "rx", "ext")}
                           | {"request": v["service"] + v["identifier"], "frames": got})
    head = {
        "vehicle": VEHICLE, "year": int(YEAR),
        "source": "Recorded replies from OBDb (https://github.com/OBDb), by way of the LKdiag PID pack",
        "licence": "CC BY-SA 4.0, see LICENSE-DATA.md",
    }
    rows = ",\n".join("  " + json.dumps(r, separators=(",", ":")) for r in replies)
    return json.dumps(head, indent=1)[:-2] + ',\n "replies": [\n' + rows + "\n ]\n}\n"


text = build()
if "--check" in sys.argv:
    sys.exit(0 if OUT.read_text() == text else "data/demo is not what tools/build_demo.py writes")
OUT.write_text(text)
print(len(json.loads(text)["replies"]), "replies,", len(text) // 1024, "KB")
