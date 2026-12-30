#!/usr/bin/env python3
"""TWICE.md: does a warning when two answers differ find the silently wrong ones? Prints counts only.

  python3 newq/twice_test.py QUESTIONS RUN1.jsonl RUN2.jsonl [--db NAME]"""
import argparse, collections, json, os, random, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fresh_test import kind  # noqa: E402
from score import same_rows  # noqa: E402


def agree(a, b):
    """Same rows in any order, numbers as in score.py from either side. Uses nothing a tool would not have: no reference, no marks of the question."""
    a, b = a["turns"][-1], b["turns"][-1]
    if a["row_count"] != b["row_count"] or len(a["rows"]) != len(b["rows"]):
        return False
    return same_rows(a["rows"], b["rows"], False) or same_rows(b["rows"], a["rows"], False)


def count(pairs):
    """pairs: (outcome 1, outcome 2, warned). Each answer that ran counts once, with the other one as its check."""
    c = collections.Counter()
    for x, y, warned in pairs:
        for o in (x, y):
            c[o] += 1
            c[o, warned] += o != "failed"
    return c


def measures(c):
    shown = c["right"] + c["silent"]
    before = c["silent"] / shown if shown else 0
    quiet = c["right", False] + c["silent", False]
    after = c["silent", False] / quiet if quiet else 0
    return before, after, after / before if before else 1.0, c["right", True] / c["right"] if c["right"] else 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("questions"); ap.add_argument("run1"); ap.add_argument("run2"); ap.add_argument("--db")
    a = ap.parse_args()
    rows = lambda p: {r["id"]: r for r in map(json.loads, open(p, encoding="utf-8"))}
    Q = {i: dict(q, money=q.get("money") or []) for i, q in rows(a.questions).items() if a.db in (None, q["dbname"])}
    A, B = rows(a.run1), rows(a.run2)
    assert set(Q) <= set(A) and set(Q) <= set(B), "a run is not complete"
    met = []
    for name, silent in (("any silent error", ("content", "label")), ("wrong in content", ("content",))):
        pairs = []
        for i, q in Q.items():
            o = [{"right": "right", "failed": "failed"}.get(k, "silent" if k in silent else "right") for k in (kind(q, A[i]), kind(q, B[i]))]
            pairs.append((*o, "failed" not in o and not agree(A[i], B[i])))
        c = count(pairs)
        before, after, ratio, cost = measures(c)
        rnd = random.Random(7)
        b = sorted(measures(count(rnd.choices(pairs, k=len(pairs))))[2] for _ in range(4000))
        met.append(ratio <= 0.60 and cost <= 0.15)
        print("%s: %d questions, two answers each: right %d, wrong %d, failed %d" % (name, len(Q), c["right"], c["silent"], c["failed"]))
        print("  warned %d: right %d, wrong %d; not warned: right %d, wrong %d" % (c["right", True] + c["silent", True], c["right", True], c["silent", True], c["right", False], c["silent", False]))
        print("  wrong: %.1f%% of all shown, %.1f%% without a warning, ratio %.2f (95%% interval %.2f to %.2f); right answers warned about %.1f%%: %s"
              % (100 * before, 100 * after, ratio, b[100], b[-101], 100 * cost, "met" if met[-1] else "not met"))
    print("RULE:", "passes" if all(met) else "passes for content only" if met[1] else "fails")


if __name__ == "__main__":
    main()
