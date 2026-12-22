#!/usr/bin/env python3
"""Which branches and errors that parity/rom/unreachable.tsv calls unreachable does this exam reach?

    unreachable.py [SEED] [PROBE]   every line reached, and with PROBE (an op) the first question that reaches it"""
import os
import sys
from pathlib import Path

if os.environ.get("PYTHONHASHSEED") != "0":
    os.execve(sys.executable, [sys.executable, *sys.argv], {**os.environ, "PYTHONHASHSEED": "0", "LC_ALL": "C.UTF-8", "PYTHONUTF8": "1"})

import exam  # noqa: E402
from branches import Branches  # noqa: E402

import original  # noqa: E402  (first, so that the modules' own lines are not counted twice)

src, arc = original.SRC, original.ARC
names = ["naomi/rom.py", "naomi/eeprom.py", "naomi/generic_patch.py", "naomi/rom_patch.py", "naomi/settings/settings.py", "settings/settings.py"]
b = Branches([(src / n, n) for n in names] + [(arc / "arcadeutils" / n, "arcadeutils/" + n) for n in ("binary.py", "filebytes.py")])
claims = []
for row in (Path(__file__).parent / "../rom/unreachable.tsv").read_text().splitlines():
    if row and not row.startswith("#"):
        place, why = row.split("\t")
        file, line, *way = place.split(":")
        claims.append((file, int(line), way[0] if way else None, why))
where = {}
for key, (line, _, _) in b.all.items():
    where.setdefault((key[0], line, "jump" if key[4] else "next"), []).append(key)
first, unknown = {}, set()
seed = int(sys.argv[1]) if len(sys.argv) > 1 else 1
for question, answer in exam.generate(seed, 1.0, [s for s in exam.suites() if not s.startswith("netdimm")]):
    for file, line, way, why in claims:
        if (file, line, way) in first:
            continue
        if way is None:
            hit = (file, line) in b.lines
        else:
            keys = where.get((file, line, way), [])
            hit = any(k in b.hit for k in keys)
            if not keys:
                unknown.add((file, line, way))
        if hit:
            first[(file, line, way)] = question["id"]
b.stop()
seen = [c for c in claims if c[:3] in first]
for file, line, way, why in seen:
    # One claim covers every test on its line. It is wrong only when none of them is left unreached.
    tests = where.get((file, line, way), [])
    left = [b.all[k][2] for k in tests if k not in b.hit]
    note = f"{len(tests) - len(left)} of {len(tests)} tests on this line, not the one at column {left}" if left else "WHOLLY"
    print(f"REACHED {file}:{line}{':' + way if way else ''}\t{note}\t{first[(file, line, way)]}\t{why}")
print(f"{len(claims)} claims ({sum(c[2] is not None for c in claims)} branches), {len(seen)} reached ({sum(c[2] is not None for c in seen)} branches), not found here: {sorted(unknown)}")
