#!/usr/bin/env python3
"""Explain every difference between the rom port's answers and the original's.

    port_rom.py fit QUESTIONS ANSWERS     write rom-questions-fit.jsonl and rom-answers-fit.jsonl beside QUESTIONS
    port_rom.py judge FOLDER              compare FOLDER/port-rom.jsonl and FOLDER/port-rom-fit.jsonl

A question with something the port's types cannot hold is asked again without that step ("fit"), so that everything
else in it still counts. Each rule below allows exactly one described difference, numbered as in
parity/rom/deviations.md, or names one that no entry describes. Anything else is a miss."""
import collections
import copy
import json
import os
import sys
import tempfile
from pathlib import Path

if os.environ.get("PYTHONHASHSEED") != "0":
    os.execve(sys.executable, [sys.executable, *sys.argv], {**os.environ, "PYTHONHASHSEED": "0", "LC_ALL": "C.UTF-8", "PYTHONUTF8": "1"})

import compare  # noqa: E402
from values import blob, compact, shrink  # noqa: E402


def outside(v, low, high):
    return isinstance(v, int) and not low <= v < high


def bytes_only(d):
    return d is None or any(outside(d[k], 0, 256) for k in ("coin_setting", "coin_1_rate", "coin_2_rate", "credit_rate", "bonus"))


def refused(s):
    """Why the port cannot be asked this step, or None. Decided from the question alone."""
    op, v = s["op"], s.get("value")
    if op in ("ee.set", "fb.set") or (op == "ee.section" and s["act"] == "set"):
        if isinstance(v, dict):
            return "16: bytes where one number belongs"
        return "16: a number that is no byte" if outside(v, 0, 256) else None
    if op == "rom.set":
        f = s["field"]
        if f == "version" and not isinstance(v, str):
            return "16: a version there is not"
        if f == "defaults" and any(bytes_only(d) for _, d in v):
            return "16: defaults that are no bytes"
        if f.endswith("executable") and any(outside(n, 0, 2**32) for n in [v["entrypoint"], *[n for x in v["sections"] for n in x]]):
            return "16: a number that is no 32 bits"
    if op == "ee.default" and s.get("system_defaults") is not None and bytes_only(s["system_defaults"]):
        return "16: defaults that are no bytes"
    if op == "ee.validate" and s.get("serial") is not None and len(blob(s["serial"])) != 4:
        return "16: a serial that is not four bytes"
    if op == "rp.patch_bytesequence" and outside(s["sentinel"], 0, 256):
        return "16: a number that is no byte"
    if op.startswith("rp.add_or_update") and any(outside(s.get(k), 0, 2**32) for k in ("location", "debug", "options")):
        return "16: a number that is no 32 bits"
    if op == "setting.new" and s["size"] == "UNKNOWN":
        return "16: a setting without a size"
    if op == "cond.equal" and s["kind"] != s["other"]:
        return "16: different types do not compare"
    if op == "nd.crc":
        return "another crate"
    return None


def by_hand(q):
    """Reading data with a hand-made config: the original leaves the values it read in the config's own settings."""
    return any(s["op"] == "sc.of" for s in q["steps"]) and any(s["op"] == "st.from_config" for s in q["steps"])


def afresh(steps):
    """The same steps, with the hand-made settings made again before each use."""
    made, held, out = {}, {}, []
    for s in steps:
        if s["op"] in ("st.of", "sc.of"):
            out += [made[n] for n in dict.fromkeys(s["settings"]) if n in made]
            held[s["as"]] = s
        elif s["op"] == "st.from_config" and s["config"] in held:
            c = held[s["config"]]
            out += [made[n] for n in dict.fromkeys(c["settings"]) if n in made] + [c]
        elif s["op"] == "setting.new":
            made[s["as"]] = s
        out.append(s)
    return out


def wanted(q):
    return not q["id"].startswith("netdimm")


def fit(questions, answers):
    import original
    folder, n = Path(questions).parent, 0
    with tempfile.TemporaryDirectory(dir="/dev/shm") as tmp, open(questions) as f, open(folder / "rom-questions-fit.jsonl", "w") as qf, open(folder / "rom-answers-fit.jsonl", "w") as af:
        for q in map(json.loads, f):
            if not wanted(q) or not (by_hand(q) or any(refused(s) for s in q["steps"])):
                continue
            steps = [s for s in q["steps"] if not refused(s)]
            if not steps:
                continue
            q = {**q, "steps": afresh(steps) if by_hand(q) else steps}
            answer, _ = original.run_case(copy.deepcopy(q), tmp)
            qf.write(compact(q) + "\n")
            af.write(compact({"id": q["id"], **shrink(answer)}) + "\n")
            n += 1
    print(n, "questions asked again in a form the port's types allow")


FAMILIES = {"UnicodeDecodeError|UnicodeEncodeError": "one error for reading and writing text", "TypeError|AttributeError": "one error for a wrong type",
            "OSError|ValueError|io.UnsupportedOperation": "the system's own error", "io.UnsupportedOperation|PermissionError": "the system's own error"}


def step_reason(s, want, got):
    if "unsupported" in got:
        why = refused(s)
        if why and why != "another crate":
            return why + (" (refused by the original too)" if "err" in want else " (ACCEPTED by the original)")
        return why
    if "err" in want and "err" in got:
        w, g = want["err"], got["err"]
        kinds = g["type"].split("|")
        if len(kinds) > 1 and w["type"] in kinds and w["by"] == "python" and compare.step(want, {**got, "err": {**g, "type": w["type"]}}) == "match":
            return "error kinds: " + FAMILIES[g["type"]]
        if w["type"] == g["type"] == "IndexError" and w["msg"] == "FileBytes index out of range" and g["msg"] == "position is out of range":
            return "wording: a position past the end of a FileBytes"
        if s["op"] == "gp.patch_rom" and w["type"] == "Exception" and w["at"] in ("naomi/generic_patch.py:21", "naomi/generic_patch.py:44"):
            return "a private function gives none instead of two errors nobody sees"
    if s["op"] == "rp.change" and s["loc"] < 0 and "b" in s["data"] and "ok" in want:
        return "UNDESCRIBED: change at a place before zero in plain bytes"
    return None


def reasons(q, want, got):
    if got is None:
        return ["MISS no answer"]
    found, results = [], got["results"]
    if len(results) != len(want["results"]):
        return [f"MISS {len(results)} steps instead of {len(want['results'])}: {compact(results[-1])[:200]}"]
    lost, read = False, False
    for i, (s, w, g) in enumerate(zip(q["steps"], want["results"], results)):
        if compare.step(w, g) != "match":
            if lost and "unsupported" not in g:
                found.append("follows a step that was not asked, counted in the fit")
                continue
            if read and s["op"] in ("st.str", "st.to_bytes") and "unsupported" not in g:
                found.append("UNDESCRIBED: reading with a config leaves values in the config itself, counted in the fit")
                continue
            found.append(step_reason(s, w, g) or f"MISS step {i} {compact(s)[:200]}\n     original {compact(w)[:400]}\n     port     {compact(g)[:400]}")
        lost |= "unsupported" in g
        read |= s["op"] == "st.from_config" and by_hand(q)
    return found


def judge(folder, show=20):
    folder, bad = Path(folder), 0
    for kind in ("", "-fit"):
        first = "" if not kind else "rom-"
        if kind and not (folder / "rom-questions-fit.jsonl").exists():
            continue
        questions, answers = compare.load(folder / f"{first}questions{kind}.jsonl"), compare.load(folder / f"{first}answers{kind}.jsonl")
        port = compare.load(folder / f"port-rom{kind}.jsonl")
        table, seen, cases, steps = collections.Counter(), {}, collections.Counter(), collections.Counter()
        for key, q in questions.items():
            if not wanted(q):
                continue
            why = reasons(q, answers[key], port.get(key))
            cases["match" if not why else "miss" if any(w.startswith("MISS") for w in why) else "explained"] += 1
            steps["all"] += len(q["steps"])
            steps["not the same"] += len(why)
            for w in why:
                label = "MISS" if w.startswith("MISS") else w
                table[label] += 1
                seen.setdefault(label, []).append(key)
                if label == "MISS" and bad < int(show):
                    print(key, q["kind"], w)
                bad += label == "MISS"
        print(f"{folder.name}{kind}: {sum(cases.values())} cases {dict(cases)}, {dict(steps)} steps")
        for label, n in sorted(table.items()):
            print(f"   {n:5} steps in {len(set(seen[label])):4} cases   {label}   {', '.join(dict.fromkeys(seen[label][:3]))}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(fit(*sys.argv[2:]) if sys.argv[1] == "fit" else judge(*sys.argv[2:]))
