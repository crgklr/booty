#!/usr/bin/env python3
"""The exam. `exam.py --help` lists the commands; README.md explains the files."""
import argparse
import collections
import json
import os
import random
import sys
import tempfile
import time
from pathlib import Path

if os.environ.get("PYTHONHASHSEED") != "0":
    os.execve(sys.executable, [sys.executable, *sys.argv], {**os.environ, "PYTHONHASHSEED": "0", "LC_ALL": "C.UTF-8", "PYTHONUTF8": "1"})

import compare  # noqa: E402
from values import compact, shrink  # noqa: E402


def suites(real=False):
    if real:
        import gen_real
        return gen_real.SUITES
    import gen_net
    import gen_rom
    import gen_settings
    return {**gen_rom.SUITES, **gen_settings.SUITES, **gen_net.SUITES}


def generate(seed, scale, only, real=False):
    """Every case with the original's answer. Making a network case also writes its script."""
    import original
    with tempfile.TemporaryDirectory(dir="/dev/shm" if os.path.isdir("/dev/shm") else None) as tmp:
        for name, (cases, n) in suites(real).items():
            if only and name not in only:
                continue
            for i, (kind, body) in enumerate(cases(random.Random(f"{seed}:{name}"), int(n * scale))):
                case = body if isinstance(body, dict) else {"steps": body}
                answer, ran = original.run_case(case, tmp)
                question = {"id": f"{name}/{i}", "kind": kind, **case}
                if case.get("net") is not None:
                    question["net"] = ran.net.recorded()
                    question["seconds"] = answer["info"]["seconds"]
                yield question, {"id": question["id"], **shrink(answer)}


def folder(args, seed):
    d = Path(args.dir) if args.dir else Path(__file__).resolve().parent / "../../.cache/exam/runs" / str(seed)
    d.mkdir(parents=True, exist_ok=True)
    return d.resolve()


def make(args):
    d, start, count, steps = folder(args, args.seed), time.time(), collections.Counter(), collections.Counter()
    with open(d / "questions.jsonl", "w") as q, open(d / "answers.jsonl", "w") as a:
        for question, answer in generate(args.seed, args.scale, args.only, args.real):
            q.write(compact(question) + "\n")
            a.write(compact(answer) + "\n")
            suite = question["id"].rsplit("/", 1)[0]
            count[suite] += 1
            for r in answer["results"]:
                steps["error" if "err" in r else "skipped" if "skipped" in r else "hang" if "hang" in r else "value"] += 1
    for name, n in count.items():
        print(f"{n:6} {name}")
    print(f"{sum(count.values()):6} cases, {sum(steps.values())} steps {dict(steps)}, seed {args.seed}, {time.time() - start:.0f} s, in {d}")


def replay(args):
    """Answer the questions again with the original, from the files alone."""
    import original
    with tempfile.TemporaryDirectory(dir="/dev/shm") as tmp, open(args.questions) as f:
        for case in map(json.loads, f):
            answer, _ = original.run_case(case, tmp)
            print(compact({"id": case["id"], **shrink(answer)}))


def check(args):
    want, got = compare.load(args.answers), compare.load(args.port)
    table, shown = collections.defaultdict(collections.Counter), 0
    for key, w in want.items():
        verdict, why = compare.case(w, got.get(key))
        table[key.rsplit("/", 1)[0]][verdict] += 1
        if verdict != "match" and shown < args.show:
            shown += 1
            print(f"{verdict:5} {key}: {why}")
            if why and why.startswith("step "):
                i = int(why[5:])
                mine = got[key].get("results", []) if key in got else []
                print("      original:", compact(w["results"][i])[:400])
                print("      port:    ", compact(mine[i])[:400] if i < len(mine) else "nothing")
    total = collections.Counter()
    for name, c in table.items():
        total.update(c)
        print(f"{name:24} {c['match']:6} match {c['text']:5} text {c['miss']:5} miss")
    extra = set(got) - set(want)
    print(f"{'all':24} {total['match']:6} match {total['text']:5} text {total['miss']:5} miss of {sum(total.values())}" + (f", {len(extra)} unknown answers" if extra else ""))
    return 0 if total["match"] == sum(total.values()) and not extra else 1


def cover(args):
    from branches import Branches
    import original  # noqa: F401  (finds the source; its modules load again below, so that module lines count)
    src, arc = original.SRC, original.ARC
    names = ["naomi/rom.py", "naomi/eeprom.py", "naomi/generic_patch.py", "naomi/rom_patch.py", "naomi/settings/settings.py", "settings/settings.py", "netdimm/netdimm.py", "netdimm/message.py"]
    b = Branches([(src / n, n) for n in names] + [(arc / "arcadeutils" / n, "arcadeutils/" + n) for n in ("binary.py", "filebytes.py")])
    count = sum(1 for _ in generate(args.seed, args.scale, None))
    b.stop()
    totals, missed, lines = b.report()
    print(f"# {count} cases, seed {args.seed}")
    for name, (hit, every, _, _) in totals.items():
        print(f"{name}: {hit}/{every} branches")
    print(f"all: {sum(t[0] for t in totals.values())}/{sum(t[1] for t in totals.values())} branches")
    reasons, unexplained = {}, 0
    for row in (Path(__file__).parent / "unreached.tsv").read_text().splitlines()[1:]:
        file, line, way, why = row.split("\t")
        reasons[(file, int(line), way)] = why
    for name, rows in missed.items():
        for line, to, col, where, way in rows:
            why = reasons.get((name, line, way))
            unexplained += why is None
            print(f"missed\t{name}:{line}:{col}\t-> {to}\t{where}\t{way}\t{why or 'NOT EXPLAINED'}")
    print(f"{unexplained} missed branches without a reason in unreached.tsv")
    if args.lines:
        for name, rows in lines.items():
            print("lines\t", name, rows)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(required=True)

    def command(name, fn, text):
        s = sub.add_parser(name, help=text)
        s.set_defaults(fn=fn)
        return s
    for name, fn, text in (("make", make, "make questions and the original's answers"), ("cover", cover, "count the branches of the original that the cases reach")):
        s = command(name, fn, text)
        s.add_argument("--seed", type=int, default=1)
        s.add_argument("--scale", type=float, default=1.0, help="how many random cases, 1 is the usual run")
        s.add_argument("--only", nargs="*", help="suites")
        s.add_argument("--dir")
        s.add_argument("--real", action="store_true", help="the owner's game files instead of made-up ones")
        s.add_argument("--lines", action="store_true")
    s = command("replay", replay, "answer questions again with the original, on standard output")
    s.add_argument("questions")
    s = command("check", check, "compare a port's answers; exits 0 only when all match")
    s.add_argument("answers")
    s.add_argument("port")
    s.add_argument("--show", type=int, default=20)
    args = p.parse_args()
    sys.exit(args.fn(args) or 0)


if __name__ == "__main__":
    main()
