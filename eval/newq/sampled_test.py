#!/usr/bin/env python3
"""SAMPLED.md: two answers at the model's own sampling settings. The second look only where the first answers differ, a warning if they still do. Prints counts only.

  python3 newq/sampled_test.py QUESTIONS CHECKS1 CHECKS2 LOOK1 LOOK2      (checks.jsonl and both.jsonl of continue_run.py)"""
import collections, json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fresh_test import kind  # noqa: E402
from twice_test import agree  # noqa: E402

ran = lambda r: r["turns"][-1]["status"] == "ok"


def steps(first, other, look, look_other):
    """The answer shown for the first attempt, whether it gets a warning, whether looks were needed."""
    if ran(first) and ran(other) and agree(first, other):
        return first, False, False
    return look, ran(look) and ran(look_other) and not agree(look, look_other), True


def shares(kinds, wrong):
    """kinds: [(kind, warned)] -> wrong share of all shown, wrong share without a warning, right answers warned about"""
    s = [(k in wrong, w) for k, w in kinds if k != "failed"]
    quiet, right = [x for x, w in s if not w], [w for x, w in s if not x]
    return sum(x for x, _ in s) / max(1, len(s)), sum(quiet) / max(1, len(quiet)), sum(right) / max(1, len(right))


def verdict(today, quiet, cost):
    if cost > 0.15 or quiet >= today:
        return "does not work"
    return "works" if quiet <= 0.75 * today else "undecided"


def main():
    load = lambda p: {r["id"]: r for r in map(json.loads, open(p, encoding="utf-8"))}
    Q = {i: dict(q, money=q.get("money") or []) for i, q in load(sys.argv[1]).items()}
    C, K = [load(p) for p in sys.argv[2:4]], [load(p) for p in sys.argv[4:6]]
    assert all(set(Q) <= set(x) for x in C + K), "a run is not complete"
    for db in [None] + sorted({q["dbname"] for q in Q.values()}):
        ids = [i for i, q in Q.items() if db in (None, q["dbname"])]
        today = [(kind(Q[i], K[r][i]), False) for r in (0, 1) for i in ids]
        got = [steps(C[r][i], C[1 - r][i], K[r][i], K[1 - r][i]) for r in (0, 1) for i in ids]
        new = [(kind(Q[i], g[0]), g[1]) for i, g in zip(ids * 2, got)]
        print("%s: %d questions, %d answers; looks needed for %d" % (db or "all", len(ids), len(new), sum(g[2] for g in got)))
        for name, ks in (("one answer and its look", today), ("two answers", new)):
            print("  %-24s %s" % (name, dict(sorted(collections.Counter(k + (", warned" if w else "") for k, w in ks).items()))))
        for name, wrong in (("in content", ("content",)), ("any silent error", ("content", "label"))):
            t, (_, quiet, cost) = shares(today, wrong)[0], shares(new, wrong)
            print("  %-17s today %.1f%%, without a warning %.1f%%, right answers warned about %.1f%%" % (name, 100 * t, 100 * quiet, 100 * cost))
            if db is None and name == "in content":
                print("  RULE:", verdict(t, quiet, cost))


if __name__ == "__main__":
    main()
