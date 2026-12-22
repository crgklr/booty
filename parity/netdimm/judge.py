"""Runs the original and the Rust version through the same cases, compares everything, and keeps the score.

usage: judge.py [--seed N] [--random N] [--note TEXT] [--write]
  --write updates inventory.tsv and adds a line to scores.tsv
"""
import argparse
import collections
import json
import multiprocessing
import os
import subprocess
import sys
import tempfile
import time

import original
import cases as case_list
import tcp
from inventory import inventory

import coverage

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.join(HERE, "..", "..")
SOURCE = os.path.join(original.CACHE, "original")
RUST = os.path.join(os.environ.get("CARGO_TARGET_DIR", os.path.join(APP, "target")), "debug", "examples", "parity")
SHARDS = 4
MONITOR = 3


class Watch:
    """Which lines, functions and arguments of the original each case used."""

    def __init__(self):
        self.lines, self.calls = set(), set()
        events = sys.monitoring.events
        sys.monitoring.use_tool_id(MONITOR, "judge")
        sys.monitoring.register_callback(MONITOR, events.LINE, self.line)
        sys.monitoring.register_callback(MONITOR, events.PY_START, self.start)
        sys.monitoring.set_events(MONITOR, events.LINE | events.PY_START)

    def line(self, code, number):
        file = original.FILES.get(code.co_filename)
        if file:
            self.lines.add((file, number))
        return sys.monitoring.DISABLE

    def start(self, code, _):
        file = original.FILES.get(code.co_filename)
        if not file:
            return sys.monitoring.DISABLE
        name = code.co_qualname.replace("<locals>.", "")
        self.calls.add((file, name, None))
        frame = sys._getframe(1)
        for argument in code.co_varnames[:code.co_argcount + code.co_kwonlyargcount]:
            # An argument left at its default says nothing about that option.
            value = frame.f_locals.get(argument)
            if value is not None and value is not False:
                self.calls.add((file, name, argument))
        return None

    def take(self):
        got = self.lines, self.calls
        self.lines, self.calls = set(), set()
        sys.monitoring.restart_events()
        return got


def original_shard(shard, counts):
    """Run these cases on the original. The scripts for Rust go to a file, grouped by environment."""
    counter = coverage.Coverage(data_file=counts, branch=True, include=[os.path.join(SOURCE, "netdimm", "*.py")])
    counter.start()
    watch = Watch()
    results = []
    for case in shard:
        watch.take()
        began = time.time()
        outcome, script, took = original.run_case(case)
        results.append((case["id"], outcome, (script, took, time.time() - began), *watch.take()))
    counter.stop()
    counter.save()
    sys.monitoring.free_tool_id(MONITOR)
    return results


def rust(cases, scripts):
    """The outcome of every case in Rust, by id."""
    groups = collections.defaultdict(list)
    for case in cases:
        groups[json.dumps(case.get("env", {}), sort_keys=True)].append(case)
    outcomes, running = {}, []
    with tempfile.TemporaryDirectory() as folder:
        for number, (env, group) in enumerate(groups.items()):
            for part in range(SHARDS if len(group) > 100 else 1):
                piece = group[part::SHARDS] if len(group) > 100 else group
                path = os.path.join(folder, f"{number}-{part}")
                with open(path, "w") as file:
                    for case in piece:
                        file.write(json.dumps({**case, "world": None, "script": scripts[case["id"]]}) + "\n")
                with open(path + ".out", "w") as out:
                    process = subprocess.Popen([RUST, "replay", path], stdout=out, env={**os.environ, **json.loads(env)})
                running.append((process, piece, path + ".out"))
        for process, piece, path in running:
            process.wait()
            with open(path) as file:
                for case, line in zip(piece, file):
                    outcomes[case["id"]] = json.loads(line)
    return outcomes


def differences(expected, got):
    if got is None:
        return "Rust crashed"
    got["log"] = original.plain_numbers(got["log"])
    expected = json.loads(json.dumps(expected))
    for key in expected:
        if not (original.same_log(expected[key], got[key]) if key == "log" else expected[key] == got.get(key)):
            return f"{key}: original {json.dumps(expected[key])[:300]} | rust {json.dumps(got.get(key))[:300]}"
    return None


def gave_up(got):
    return got is not None and got["steps"][-1].get("error") == "stuck"


def hopeless_differences(expected, took, got):
    """Rust stopped waiting. That is right only if the original waited over a minute or forever at that same step,
    and everything before it was the same."""
    if not gave_up(got):
        return f"original {expected['steps'][-1]} | rust {got and got['steps'][-1]}"
    last = len(got["steps"]) - 1
    if took[last] <= 60:
        return "Rust gave up too early"
    if json.loads(json.dumps(expected["steps"][:last])) != got["steps"][:-1]:
        return "steps before the hang differ"
    if len(expected["connections"]) < len(got["connections"]):
        return "made other connections"
    for theirs, ours in zip(expected["connections"], got["connections"]):
        if not theirs["sent"].startswith(ours["sent"]):
            return "sent something else"
    return None


def read_table(name):
    """`key<TAB>text` lines."""
    table = {}
    with open(os.path.join(HERE, name)) as file:
        for line in file:
            if line.strip() and not line.startswith("#"):
                key, text = line.rstrip("\n").split("\t")
                table[key] = text
    return table


def judge_inventory(results, matched):
    counterparts, unreachable = read_table("counterparts.tsv"), read_table("unreachable.tsv")
    line_cases, call_cases = collections.Counter(), collections.Counter()
    for ident, _, _, lines, calls in results:
        if ident in matched:
            line_cases.update(lines)
            call_cases.update(calls)
    compared = {"constants"} & matched
    rows, stale = [], set(counterparts)
    for lister in inventory(SOURCE):
        functions = {name for kind, _, _, name in lister.items if kind == "function"}
        for kind, file, line, name in lister.items:
            key = f"{file}:{name}"
            scope = name.split(".self.")[0] if ".self." in name else name.rsplit(".", 1)[0]
            if kind == "function":
                count = call_cases[file, name, None]
            elif kind == "parameter":
                count = call_cases[file, scope, name.rsplit(".", 1)[1]]
            elif kind in ("raise", "effect", "option"):
                count = line_cases[file, line]
            elif kind == "class":
                count = max((call_cases[file, f, None] for f in functions if f.startswith(name + ".")), default=0)
                count = count or sum(line_cases[file, n] for n in lister.mentions.get(name, ()))
            elif kind == "constant" and (name.isupper() or "Enum." in name or name.endswith("DEFAULT_TIMEOUTS")):
                count = len(compared)
            else:
                count = sum(line_cases[file, n] for n in lister.mentions.get(name.rsplit(".", 1)[-1], ()))
            ported = counterparts.get(key) or counterparts.get(f"{file}:{scope}.*") or ""
            stale -= {key, f"{file}:{scope}.*"}
            state = "different" if ported.startswith("deviation ") else "matching" if ported and count else "unreachable" if key in unreachable else "missing"
            rows.append((kind, f"{file}:{line}", name, ported or unreachable.get(key, "-"), str(count), state))
    return rows, stale


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--random", type=int, default=2000)
    parser.add_argument("--note", default="")
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--show", metavar="CASE", help="write both outcomes of this case to target/*.json")
    parser.add_argument("--slow", action="store_true", help="list the cases that take longest")
    options = parser.parse_args()
    started = time.time()

    rng = case_list.random.Random(options.seed)
    known = list(case_list.written(rng))
    guesses = [case_list.random_case(options.seed * 1_000_000 + n) for n in range(options.random)]
    cases, hopeless = known + guesses, list(case_list.hopeless())
    assert len({case["id"] for case in cases + hopeless}) == len(cases + hopeless)

    everything = cases + hopeless
    folder = tempfile.TemporaryDirectory()
    counts = [os.path.join(folder.name, f"counts-{n}") for n in range(SHARDS)]
    with multiprocessing.get_context("fork").Pool(SHARDS + 1, maxtasksperchild=1) as pool:
        real = pool.apply_async(tcp.run, (RUST, options.seed))
        work = [(everything[n::SHARDS], counts[n]) for n in range(SHARDS)]
        results = [result for shard in pool.starmap(original_shard, work, chunksize=1) for result in shard]
        tcp_misses, tcp_count = real.get()
    outcomes = {ident: outcome for ident, outcome, *_ in results}
    replies = rust(everything, {ident: script for ident, _, (script, _, _), *_ in results})

    times = {ident: took for ident, _, (_, took, _), *_ in results}
    hung = {c["id"] for c in everything if times[c["id"]][-1] == float("inf") or gave_up(replies.get(c["id"]))}
    misses = {c["id"]: "the original does not hang" for c in hopeless if c["id"] not in hung}
    for case in everything:
        ident = case["id"]
        if ident in hung:
            difference = hopeless_differences(outcomes[ident], times[ident], replies.get(ident))
        else:
            difference = differences(outcomes[ident], replies.get(ident))
        if difference:
            misses[ident] = difference
    misses |= tcp_misses
    known_differences = read_table("known.tsv")
    for ident in known_differences:
        # A listed difference must stay a difference, and is never counted as a match.
        misses[ident] = misses.get(ident) and "listed" or "listed as a difference, but matches"
    listed = {ident for ident, difference in misses.items() if difference == "listed"}
    for ident in listed:
        del misses[ident]

    counter = coverage.Coverage(data_file=os.path.join(folder.name, "counts"), branch=True)
    counter.combine(counts)
    branches = reached = 0
    unreached = []
    reasons = read_table("unreachable.tsv")
    for path, name in original.FILES.items():
        analysis = counter._analyze(path)
        numbers = analysis.numbers
        branches += numbers.n_branches
        reached += numbers.n_branches - numbers.n_missing_branches
        for line, ends in sorted(analysis.missing_branch_arcs().items()):
            unreached += [f"{name}:{line}->{end}" for end in ends]
    unexplained = [arc for arc in unreached if arc not in reasons]

    matched = {case["id"] for case in everything} - set(misses) - listed
    rows, stale = judge_inventory(results, matched)
    covered = sum(row[-1] == "matching" for row in rows)
    total = len(everything) + tcp_count

    groups = collections.defaultdict(list)
    for ident, difference in misses.items():
        groups[difference[:70]].append((ident, difference))
    if options.slow:
        for spent, ident in sorted(((r[2][2], r[0]) for r in results), reverse=True)[:15]:
            print(f"{spent:.1f} s: {ident}")
    if options.show:
        for name, outcome in ("original", outcomes), ("rust", replies):
            with open(os.path.join(APP, "target", f"{name}.json"), "w") as file:
                json.dump(outcome[options.show], file, indent=1)
    for group in sorted(groups.values(), key=len, reverse=True)[:12]:
        print(f"MISS x{len(group)}: {group[0][0]}: {group[0][1]}")
    for row in rows:
        if row[-1] == "missing":
            print("NOT COVERED:", *row)
    if stale:
        print("NOT IN THE SOURCE:", *sorted(stale))
    print("UNREACHED BRANCHES WITHOUT A REASON:", *unexplained or ["none"])
    unreachable = sum(row[-1] == "unreachable" for row in rows)
    different = sum(row[-1] == "different" for row in rows)
    print(f"seed {options.seed}: covered {covered}/{len(rows)} ({unreachable} unreachable, see unreachable.tsv; "
          f"{different} left out, see deviations.md), "
          f"matching {total - len(misses) - len(listed)}/{total} ({tcp_count} over real connections, "
          f"{len(hung)} where the original hangs, {len(listed)} listed in deviations.md), "
          f"branches {reached}/{branches} ({len(unreached) - len(unexplained)} explained), {time.time() - started:.0f} s")

    if options.write:
        with open(os.path.join(HERE, "inventory.tsv"), "w") as file:
            file.write("kind\tsource\tname\trust\tcases\tstate\n")
            file.writelines("\t".join(row) + "\n" for row in rows)
        with open(os.path.join(HERE, "scores.tsv"), "a") as file:
            file.write(f"{options.seed}\t{options.random}\t{covered}/{len(rows)}\t{total - len(misses) - len(listed)}/{total}\t"
                       f"{reached}/{branches}\t{options.note}\n")
    bad = misses or unexplained or stale or covered + unreachable + different != len(rows)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
