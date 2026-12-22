#!/usr/bin/env python3
"""Explain every difference between the netdimm port's answers and the original's.

    port_net.py fit QUESTIONS ANSWERS     write questions-fit.jsonl and answers-fit.jsonl beside QUESTIONS
    port_net.py judge FOLDER [NAME]       compare FOLDER/port.jsonl and FOLDER/port-fit.jsonl (or NAME.jsonl, without the fit)

A question with a number the port's types cannot hold, or a callback that fails, is asked again without that
step ("fit"), so that everything else in it still counts. Each rule below allows exactly what one entry of
parity/netdimm/deviations.md says, or names a difference that no entry describes. Anything else is a miss."""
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
from values import compact, shrink  # noqa: E402

U32 = {"addr", "offset", "length", "limit", "value"}


def refused(step):
    """Why the port cannot be asked this step, or None."""
    def outside(v, top):
        return isinstance(v, int) and not isinstance(v, bool) and not 0 <= v < top
    if any(outside(step.get(k), 2**32) for k in U32) or outside(step.get("data"), 2**32) or outside(step.get("seed"), 2**32):
        return "32 bits"
    if step["op"] == "pk.send_message" and outside(step["id"], 2**16):
        return "message id"
    if step["op"] == "nd.private":
        tops = {"set_host_mode": [256], "set_dimm_mode": [256], "exchange_host_mode": [256, 256], "exchange_dimm_mode": [256, 256], "set_information": [2**32, 2**64], "set_time_limit": [2**32]}
        if any(outside(v, t) for v, t in zip(step.get("args", []), tops.get(step["name"], []))):
            return "private call"
    return None


def fit(questions, answers):
    import original
    folder, n = Path(questions).parent, 0
    with tempfile.TemporaryDirectory(dir="/dev/shm") as tmp, open(questions) as f, open(folder / "questions-fit.jsonl", "w") as qf, open(folder / "answers-fit.jsonl", "w") as af:
        for q in map(json.loads, f):
            if not q["id"].startswith("netdimm.") or not any(refused(s) or s.get("log") == "fail" for s in q["steps"]):
                continue
            assert not any(s["op"] == "nd.open" for s in q["steps"]) and not any("connect" in p for p in q["net"]), q["id"]
            steps, plans, at = [], [], 0
            for s in q["steps"]:
                uses = s["op"].startswith(("nd.", "pk.")) and s["op"] not in ("nd.new", "nd.state", "nd.repr", "nd.crc", "pk.state", "pk.set_state", "pk.checksum_valid", "pk.checksum_stamp")
                # A message uses one connection for its settings and one for each packet; those with odd ids have one packet.
                count = (2 if s["op"] == "pk.send_message" else 1) if uses else 0
                if not refused(s):
                    steps.append({k: v for k, v in s.items() if v != "fail"})
                    plans += q["net"][at:at + count]
                at += count
            new = {**q, "steps": steps, "net": plans}
            answer, _ = original.run_case(copy.deepcopy(new), tmp)
            qf.write(compact(new) + "\n")
            af.write(compact({"id": q["id"], **shrink(answer)}) + "\n")
            n += 1
    print(n, "questions asked again without what the port's types rule out")


def whole(q):
    """The same question, with a connection that takes everything."""
    q = copy.deepcopy(q)
    for p in q["net"]:
        p["steps"] = [s for s in p["steps"] if s[0] != "sendmax"]
    return q


def step_reason(q, i, want, got):
    s = q["steps"][i]
    if "unsupported" in got:
        why = refused(s)
        if s.get("log") == "fail":
            return "11: a log callback cannot fail"
        if why == "private call":
            return "10: argument of a private call"
        if why == "32 bits" and "err" in want:
            return "10: the original refuses the number"
        if why:
            # Entry 10 names what the original accepts, one by one.
            kinds = {"message id": "message id cut to 16 bits"} if why == "message id" else {}
            named = kinds.get(why) or ("value of a status register cut to 24 bits" if s["op"].startswith("pk.write_") else "any number for a checksum" if s["op"].startswith("pk.checksum") else
                                       "nothing for a negative length" if s["op"].startswith("nd.") and s.get("length", 0) < 0 else None)
            return f"10: the original accepts it, as described ({named})" if named else f"UNDESCRIBED: the original accepts this number ({why}, {s['op']})"
        return None
    if "err" in want and "err" in got and "cause" in want["err"]:
        same = copy.deepcopy(got)
        same["err"]["cause"] = want["err"]["cause"]
        theirs, ours = want["err"]["cause"], got["err"].get("cause") or {}
        if compare.step(want, same) != "match":
            return None
        closed = any(["eof"] in p["steps"] for p in q["net"])
        if theirs["type"] == "NetDimmException" and theirs["by"] == "source" and ours.get("type") == "end of data" and closed:
            return "2: closed connection"
    if s["op"] == "nd.state" and any(not v.isascii() for x in q["steps"] for v in x.get("env", {}).values()):
        a, b = dict(want["ok"]), dict(got["ok"])
        if a.pop("timeout") != b.pop("timeout") and a == b:
            return "8: digits outside ASCII"
    return None


def reasons(q, want, got, original_whole):
    if got is None:
        return ["MISS no answer"]
    found, results = [], got["results"]
    if len(results) != len(want["results"]):
        return [f"MISS {len(results)} steps instead of {len(want['results'])}: {compact(results[-1])[:200]}"]
    for i, (w, g) in enumerate(zip(want["results"], results)):
        if compare.step(w, g) != "match":
            if "unsupported" not in g and any("unsupported" in x for x in results[:i]):
                found.append("follows a step that was not asked, counted in the fit")
                continue
            found.append(step_reason(q, i, w, g) or f"MISS step {i} {q['steps'][i]['op']}\n     original {compact(w)[:300]}\n     port     {compact(g)[:300]}")
    dropped = any("unsupported" in g for g in results)
    limited = any(s[0] == "sendmax" for p in q["net"] for s in p["steps"])
    if limited and shrink(want.get("wire")) == shrink(got["wire"]):
        found.append("MISS it loses data like the original; entry 1 says it sends everything")
    if not dropped and shrink(want.get("wire")) != shrink(got["wire"]):
        found.append("1: everything was sent" if limited and shrink(original_whole(q)["wire"]) == shrink(got["wire"]) else "MISS packets sent")
    return found


def judge(folder, name=None):
    import original
    folder, bad = Path(folder), 0
    with tempfile.TemporaryDirectory(dir="/dev/shm") as tmp:
        def original_whole(q):
            return original.run_case(whole(q), tmp)[0]
        for kind in ([""] if name else ["", "-fit"]):
            questions, answers = compare.load(folder / f"questions{kind}.jsonl"), compare.load(folder / f"answers{kind}.jsonl")
            port = compare.load(folder / f"{name or 'port'}{kind}.jsonl")
            table, first, cases = collections.Counter(), {}, collections.Counter()
            for key, q in questions.items():
                if not key.startswith("netdimm.") or (name and key not in port):
                    continue
                why = reasons(q, answers[key], port.get(key), original_whole)
                cases["match" if not why else "miss" if any(w.startswith("MISS") for w in why) else "explained"] += 1
                for w in set(why):
                    label = "MISS" if w.startswith("MISS") else w
                    table[label] += 1
                    first.setdefault(label, []).append(key.split(".", 1)[1])
                    if label == "MISS" and bad < 20:
                        print(key, q["kind"], w)
                    bad += label == "MISS"
            print(f"{folder.name}{kind}: {sum(cases.values())} cases {dict(cases)}")
            for label, n in sorted(table.items()):
                print(f"   {n:4} {label}   {', '.join(first[label][:4])}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(fit(*sys.argv[2:]) if sys.argv[1] == "fit" else judge(*sys.argv[2:]))
