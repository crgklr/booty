"""Feeds the same inputs to the source and to the port, and compares everything they answer.

Run it with parity/rom/run. See PARITY.md for the rules.
"""
import argparse, collections, concurrent.futures, itertools, json, os, random, resource, signal, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = os.environ["PARITY_SOURCE"]
PORT = os.environ["PARITY_PORT"]
# How many cases of each kind the usual run takes, the fixed ones first, and how many pieces to split them into.
USUAL = {"constants": (1, 1), "util": (400, 1), "diff": (4500, 1), "file_bytes": (700, 1), "header": (1500, 1), "eeprom": (3500, 1), "generic": (900, 1), "patcher": (1300, 3),
         "config": (3600, 3), "setting_json": (3500, 1), "unicode": (10**9, 1), "state": (6000, 1), "manager": (800, 2), "editor": (240, 2), "send": (300, 1), "real": (10**9, 3)}


class TooSlow(BaseException):
    """Not an Exception, so the source cannot catch it."""


def files():
    from arcadeutils import binary, filebytes
    import naomi, naomi.settings, settings
    paths = [binary.__file__, filebytes.__file__]
    paths += [f"{SOURCE}/{p}" for p in ("naomi/rom.py", "naomi/eeprom.py", "naomi/rom_patch.py", "naomi/generic_patch.py", "naomi/settings/settings.py", "naomi/settings/editor.py", "settings/settings.py")]
    return paths


def label(path): return "arcadeutils/" + os.path.basename(path) if "arcadeutils" in path else os.path.relpath(path, SOURCE)


def tidy(source, answer):
    """The one message the source words differently from run to run: its names are put in order."""
    if isinstance(answer, dict):
        if set(answer) == {"err"} and answer["err"][0] == "save": answer["err"][1] = source.ordered(answer["err"][1])
        for v in answer.values(): tidy(source, v)
    elif isinstance(answer, list):
        for v in answer: tidy(source, v)
    return answer


def piece(group, seed, count, part, parts, whole):
    """Judges one share of one group, in a process of its own."""
    import cases_settings, limits, monitor, real, source
    # A runaway case in the source shows up as its own miss instead of taking the whole run down.
    resource.setrlimit(resource.RLIMIT_AS, (900 << 20, 900 << 20))

    def too_slow(*_): raise TooSlow
    signal.signal(signal.SIGALRM, too_slow)
    constants = lambda: iter([{"op": "constants"}])
    make = cases_settings.Make(f"{seed}/{group}")
    requests = {"constants": constants, "real": lambda: real.cases(make, whole)}.get(group) or getattr(make, group)
    port = subprocess.Popen([PORT], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    watch, misses, slow, total, limited, started = monitor.Monitor(set(files())), [], [], 0, 0, time.time()
    for i, request in enumerate(itertools.islice(requests(), count)):
        if i % parts != part: continue
        line = json.dumps(request)
        begun = time.time()
        port.stdin.write(line + "\n")
        port.stdin.flush()
        got = port.stdout.readline()
        if got: got = tidy(source, json.loads(got))
        else:
            got = f"the port stopped: exit {port.wait()}"
            port = subprocess.Popen([PORT], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
        between = time.time()
        total += 1
        if limits.refused(got) and limits.beyond(request):
            limited += 1
            continue
        signal.alarm(600 if whole else 20)
        try:
            with watch: expected = json.loads(json.dumps(source.answer(request)))
        except TooSlow: expected = "the source took too long"
        signal.alarm(0)
        slow = sorted([*slow, (round(time.time() - begun, 2), round(between - begun, 2), i, group, clip(request, 200))], reverse=True)[:5]
        # In Python True == 1; as text they differ.
        if json.dumps(got, sort_keys=True) != json.dumps(expected, sort_keys=True): misses.append((group, request, expected, got))
    port.stdin.close()
    port.wait()
    return {"group": group, "total": total, "misses": misses[:200], "missed": len(misses), "limited": limited, "slow": slow, "lines": watch.lines, "branches": watch.branches, "functions": watch.functions, "seconds": time.time() - started, "memory": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss >> 10}


def first_difference(a, b, path=""):
    if type(a) is type(b) and isinstance(a, dict):
        for k in [*a, *(k for k in b if k not in a)]:
            if a.get(k) != b.get(k) or (k in a) != (k in b): return first_difference(a.get(k), b.get(k), f"{path}.{k}")
    if type(a) is type(b) and isinstance(a, list) and len(a) == len(b):
        for i, (x, y) in enumerate(zip(a, b)):
            if json.dumps(x) != json.dumps(y): return first_difference(x, y, f"{path}[{i}]")
    return path, a, b


def clip(v, n=1500):
    v = v if isinstance(v, str) else json.dumps(v, ensure_ascii=False)
    return v if len(v) <= n else v[:n] + f"... ({len(v)})"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--seed", default=None, help="default: a new one each run")
    p.add_argument("--scale", type=float, default=1, help="how many times the usual number of cases")
    p.add_argument("--only", default=None, help="these groups, separated by commas (never scored)")
    p.add_argument("--whole", action="store_true", help="also read whole games, start to end (the milestone run)")
    p.add_argument("--jobs", type=int, default=5)
    p.add_argument("--show", type=int, default=12, help="how many misses to print")
    p.add_argument("--slow", action="store_true", help="show the slowest cases: seconds in all, seconds in the port")
    p.add_argument("--branches", action="store_true", help="list the branches not reached")
    a = p.parse_args()
    seed = a.seed or str(random.SystemRandom().randrange(10**9))
    import inventory, monitor
    started, tasks = time.time(), []
    for group, (count, parts) in USUAL.items():
        if a.only and group not in a.only.split(","): continue
        parts = 1 if parts == 1 and a.scale <= 1 else max(parts, min(a.jobs, round(parts * a.scale)))
        tasks += [(group, seed, max(1, round(count * a.scale)), i, parts, a.whole) for i in range(parts)]
    results = []
    with concurrent.futures.ProcessPoolExecutor(a.jobs, max_tasks_per_child=1) as pool:
        for done in concurrent.futures.as_completed([pool.submit(piece, *t) for t in tasks]): 
            results.append(done.result())
            print(f"{time.time() - started:5.0f} s  {results[-1]['group']} {results[-1]['total']} cases, {results[-1]['missed']} missed, {len(tasks) - len(results)} pieces left", flush=True)

    groups = collections.defaultdict(lambda: [0, 0, 0, 0.0])
    for r in results:
        for i, k in enumerate(("total", "missed", "limited", "seconds")): groups[r["group"]][i] += r[k]
    misses = [m for r in results for m in r["misses"]]
    for group, request, expected, got in sorted(misses, key=lambda m: len(json.dumps(m[1])))[:a.show]:
        where, want, have = first_difference(expected, got)
        print(f"MISS {group}  {clip(request)}\n  at {where or 'the top'}\n  source {clip(want, 300)}\n  port   {clip(have, 300)}")
    print("\n" + "\n".join(f"{g:13} {t:7} cases {m:5} missed {n:4} past a limit {s:7.1f} s" for g, (t, m, n, s) in groups.items()))

    if a.slow:
        print("most memory, MB:", {g: max(r["memory"] for r in results if r["group"] == g) for g in {r["group"] for r in results}})
        for s in sorted((s for r in results for s in r["slow"]), reverse=True)[:25]: print("SLOW", *s)

    lines, functions, branches = (set().union(*(r[k] for r in results)) for k in ("lines", "functions", "branches"))
    every = {(path, *k): v for path in files() for k, v in monitor.every_branch(path).items()}
    reached = branches & set(every)
    unreached = sorted((label(k[0]), every[k][0], k[1].split(":")[0], every[k][1], k[3]) for k in set(every) - reached)
    reasons = inventory.unreachable()
    unexplained = [u for u in unreached if (u[0], u[1], u[4]) not in reasons]
    # A reason for something that did happen is wrong, and only a run of everything can tell the rest.
    wrong = [k for k in reasons if (k[:2] in {(label(f), l) for f, l in lines} if len(k) == 2 else k not in {(u[0], u[1], u[4]) for u in unreached})]
    if not a.only:
        for k in wrong: print("REACHED AFTER ALL", *k)
    if a.branches:
        for u in unexplained: print("NOT REACHED", *u)

    total, missed = sum(r["total"] for r in results), sum(r["missed"] for r in results)
    limited = sum(r["limited"] for r in results)
    # The package's own file holds a stand-in for the editor, and otherwise only imports.
    items = inventory.items([*files(), f"{SOURCE}/naomi/settings/__init__.py"], label)
    states = inventory.write(f"{HERE}/inventory.tsv", items, {(label(f), l) for f, l in lines}, {(label(f), k) for f, k in functions}, save=not a.only)
    covered = states["compared"]
    explained = covered + states["cannot happen"] + states["not ported"]
    print(f"\nseed {seed}, {time.time() - started:.0f} s\ncovered   {covered}/{len(items)}  {100 * covered / len(items):.2f}%  ({', '.join(f'{n} {s}' for s, n in states.items())})\nmatching  {total - missed}/{total}  {100 * (total - missed) / total:.3f}%  ({limited} of them past a stated limit, refused by the port, not asked of the source)\n"
          f"branches  {len(reached)}/{len(every)}  {100 * len(reached) / len(every):.2f}%  ({len(unexplained)} not reached and not explained)")
    if not a.only:
        path = f"{HERE}/scores.tsv"
        new = not os.path.exists(path)
        with open(path, "a") as f:
            if new: f.write("when\tseed\tscale\twhole games\tcovered\titems\tmatching\tcases\tpast a limit\tbranches\tall branches\tunexplained branches\tseconds\n")
            f.write("\t".join(map(str, [time.strftime("%Y-%m-%d %H:%M"), seed, a.scale, "yes" if a.whole else "no", covered, len(items), total - missed, total, limited, len(reached), len(every), len(unexplained), round(time.time() - started)])) + "\n")
    return 1 if missed or unexplained or wrong or explained < len(items) else 0


if __name__ == "__main__": sys.exit(main())
