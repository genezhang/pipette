#!/usr/bin/env python3
"""The rule of V2 (docs/design/coverage_step.md §7), on review_run.py's output. Prints counts only.

  python3 newq/v2_test.py --questions Q.jsonl DIR [DIR ...]

The review alone, `checks` against `both`: it passes if it mends at least 4% of the answers, breaks at most 1%, and more questions get better than worse
over all runs (two-sided sign test, p < 0.05)."""
import argparse, collections, json, os, sys
from math import comb

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import outcome  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--questions", required=True)
ap.add_argument("dirs", nargs="+")
a = ap.parse_args()
rows = lambda p: {r["id"]: r for r in map(json.loads, open(p, encoding="utf-8"))}
Q = rows(a.questions)
score, moved, how, n, whole = collections.Counter(), collections.Counter(), collections.defaultdict(collections.Counter), 0, True
for d in a.dirs:
    C, B = (rows(os.path.join(d, x + ".jsonl")) for x in ("checks", "both"))
    if set(C) != set(Q) or set(B) != set(Q):
        whole = False
        print("NOT COMPLETE:", d, len(B), "of", len(Q))
    for name, x in (("checks", C), ("checks + review", B)):
        c = collections.Counter(outcome(Q[i], x[i]) for i in x)
        print("%-24s %-16s" % (os.path.basename(d.rstrip("/")), name), "  ".join("%s %d (%.1f%%)" % (o, c[o], 100 * c[o] / max(1, len(x))) for o in ("right", "silent", "failed")))
    for i in set(C) & set(B):
        x, y = outcome(Q[i], C[i]), outcome(Q[i], B[i])
        n += 1
        moved[x, y] += x != y
        score[i] += (y == "right") - (x == "right")
        how[B[i]["how"]][x + " -> " + y] += 1
    s = [t for r in B.values() for t in r["steps"]]
    print("   review calls %d, mean %.0f s and %.0f tokens" % (len(s), sum(t["model_seconds"] or 0 for t in s) / max(1, len(s)), sum(t["completion_tokens"] or 0 for t in s) / max(1, len(s))))
for k, c in sorted(how.items(), key=lambda t: -sum(t[1].values())):
    print("  %-18s %4d  %s" % (k, sum(c.values()), dict(c)))
mended = sum(c for (x, y), c in moved.items() if y == "right")
broken = sum(c for (x, y), c in moved.items() if x == "right")
better, worse = sum(v > 0 for v in score.values()), sum(v < 0 for v in score.values())
p = min(1.0, 2 * sum(comb(better + worse, i) for i in range(min(better, worse) + 1)) / 2 ** (better + worse)) if better + worse else 1.0
ok = whole and mended >= 0.04 * n and broken <= 0.01 * n and better > worse and p < 0.05
print("mended %d of %d (needs %.1f), broken %d (at most %.1f); questions better %d, worse %d, p = %.4f: %s" % (mended, n, 0.04 * n, broken, 0.01 * n, better, worse, p, "PASSES" if ok else "does not pass" if whole else "not complete"))
