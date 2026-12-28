#!/usr/bin/env python3
"""Score dialog runs (docs/design/dialog.md §4, "What we count").

  python3 dialog/score_dialogs.py --dialogs D.json RUN.jsonl [RUN.jsonl ...]

The last step states its form and is compared as the pilot's questions are (pilot/score.py). An earlier step does not, so there only what the
reference must show counts (`need`: the columns both independent answers have): the answer may have more columns, round differently, name a
category with or without its path, and show nothing for 0. Everything else is wrong here; rows tied at a cut are sorted out by hand.
"""
import argparse, collections, itertools, json, os, sys
from decimal import Decimal

sys.path.insert(1, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "pilot"))
from score import cell, cell_eq, same_rows  # noqa: E402


def loose(v):
    v = cell(v)
    return Decimal(0) if v is None else v.rsplit(" / ", 1)[-1] if isinstance(v, str) else v


def eq(a, b):
    return cell_eq(a, b) or cell_eq(b, a)


def rows_match(a, b):
    left = list(b)
    for x in a:
        k = next((i for i, y in enumerate(left) if all(map(eq, x, y))), None)
        if k is None:
            return False
        left.pop(k)
    return True


def covers(need, got):
    """Every column of `need` is in `got`, for the same rows in any order."""
    if len(need) != len(got):
        return False
    if not need:
        return True
    need, got = [[loose(v) for v in r] for r in need], [[loose(v) for v in r] for r in got]
    fits = [[j for j in range(len(got[0])) if rows_match([[r[i]] for r in need], [[r[j]] for r in got])] for i in range(len(need[0]))]
    for tried, p in enumerate(itertools.product(*fits)):
        if tried > 5000:
            break
        if len(set(p)) == len(p) and rows_match(need, [[r[j] for j in p] for r in got]):
            return True
    return False


def verdict(d, r):
    if r["outcome"] == "failed":
        return "failed"
    s = d["steps"][r["step"] - 1]
    if r["step"] == len(d["steps"]):
        return "right" if same_rows(s["ref"]["final"], r["rows"], s["ref"]["ordered"]) else "silent"
    return "right" if any(covers(n, r["rows"]) for n in s["ref"]["need"]) else "silent"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dialogs", required=True)
    ap.add_argument("runs", nargs="+")
    a = ap.parse_args()
    D = {d["id"]: d for d in json.load(open(a.dialogs, encoding="utf-8"))}
    for f in a.runs:
        R = [json.loads(x) for x in open(f, encoding="utf-8")]
        c, wrong = collections.defaultdict(collections.Counter), []
        for r in R:
            d = D[r["id"]]
            v = verdict(d, r)
            last = r["step"] == len(d["steps"])
            c["all steps"][v] += 1
            c["last step" if last else "earlier steps"][v] += 1
            c["step %d" % r["step"]][v] += 1
            if last:
                c["last step, " + ("plain" if d["kind"] in ("add", "parts") else d["kind"])][v] += 1
                c["last step, kind " + d["kind"]][v] += 1
            if v != "right":
                wrong.append("%s/%d %s" % (r["id"], r["step"], v))
        print("==", os.path.basename(f), len(R))
        for k in sorted(c):
            print("  %-24s" % k, dict(c[k]))
        print("  ", ", ".join(wrong))


if __name__ == "__main__":
    main()
