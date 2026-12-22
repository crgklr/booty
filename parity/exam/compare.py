"""Compare a port's answers with the original's.

A step is "match" when everything is the same, "text" when only the wording of an error differs, and
"miss" otherwise. A case is as good as its worst step. Nothing is left out: a missing case is a miss."""
import json
import re

from values import shrink

NAMES = re.compile(r"(misspelled one of )(.*?)(, or you forgot)")


def text(s):
    """The original lists names from a Python set here, in an order that changes from run to run."""
    return NAMES.sub(lambda m: m[1] + " / ".join(sorted(re.findall(r'"([^"]*)"', m[2]))) + m[3], s)


def error(want, got):
    if not isinstance(got, dict) or want["type"] != got.get("type"):
        return "miss"
    for k in ("filename", "context"):
        if k in want and want[k] != got.get(k):
            return "miss"
    worst = "match"
    if want["by"] == "source" and text(want["msg"]) != text(got.get("msg", "")):
        worst = "text"
    if ("cause" in want) != bool(got.get("cause")):
        return "miss"
    if "cause" in want:
        inner = error(want["cause"], got["cause"])
        worst = inner if inner != "match" else worst
    return worst


def step(want, got):
    if got is None:
        return "miss"
    if want.get("skipped"):
        return "match" if got.get("skipped") else "miss"
    for k in ("out", "log", "progress", "hang"):
        if shrink(want.get(k)) != shrink(got.get(k)):
            return "miss"
    if "err" in want:
        return error(want["err"], got.get("err"))
    if "ok" not in want:
        return "match"
    return "match" if "ok" in got and shrink(want["ok"]) == shrink(got["ok"]) and type(want["ok"]) is type(got["ok"]) else "miss"


def case(want, got):
    """The verdict, and where it first went wrong."""
    if got is None:
        return "miss", "no answer"
    verdict, why = "match", None
    results = got.get("results", [])
    for i, w in enumerate(want["results"]):
        v = step(w, results[i] if i < len(results) else None)
        if v == "miss":
            return v, f"step {i}"
        if v == "text" and verdict == "match":
            verdict, why = v, f"step {i}"
    if len(results) != len(want["results"]):
        return "miss", "number of steps"
    if "wire" in want and shrink(want["wire"]) != shrink(got.get("wire")):
        return "miss", "packets sent"
    return verdict, why


def load(path):
    with open(path) as f:
        return {r["id"]: r for r in map(json.loads, f)}
