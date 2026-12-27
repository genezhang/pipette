#!/usr/bin/env python3
"""The test of the plain second look on the closed questions (docs/design/new_questions.md, "C1b"). Prints counts only.

  python3 newq/plain_test.py --questions Q.jsonl --saved-arm A --run SAVED.jsonl LISTDIR PLAINDIR [--run ...]

It passes if, over all runs, the checks and the plain look together
  1. leave fewer silent errors than no steps, on more questions than they leave more (two-sided sign test, p < 0.05), with no fewer right answers;
  2. leave at most 2% of the answers more silently wrong than the checks and the list did;
  3. leave at most 2% of the answers fewer right than the checks and the list did."""
import argparse, collections, json, os, sys
from math import comb

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import outcome  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--questions", required=True)
ap.add_argument("--saved-arm", required=True)
ap.add_argument("--run", nargs=3, action="append", required=True)
a = ap.parse_args()
rows = lambda p: [json.loads(x) for x in open(p, encoding="utf-8")]
Q = {q["id"]: q for q in rows(a.questions)}
NAMES = ("no steps", "checks", "checks + list", "checks + plain")
total, n, whole = {v: collections.Counter() for v in NAMES}, 0, True
diff = {(x, o): collections.Counter() for x in ("no steps", "checks + list") for o in ("silent", "right")}
moved, cost = collections.Counter(), collections.defaultdict(list)
for saved, lst, plain in a.run:
    arms = [{r["id"]: r for r in rows(saved) if r["arm"] == a.saved_arm}, *({r["id"]: r for r in rows(os.path.join(d, f + ".jsonl"))} for d, f in ((plain, "checks"), (lst, "both"), (plain, "both")))]
    whole &= all(set(x) == set(Q) for x in arms)
    print("answers:", [len(set(x) & set(Q)) for x in arms], "of", len(Q))
    for i in set(Q).intersection(*arms):
        n += 1
        o = dict(zip(NAMES, (outcome(Q[i], x[i]) for x in arms)))
        for v in NAMES:
            total[v][o[v]] += 1
        for (v, k), c in diff.items():
            c[i] += (o["checks + plain"] == k) - (o[v] == k)
        moved[o["no steps"], o["checks + plain"]] += 1
    for v, x in (("checks + list", arms[2]), ("checks + plain", arms[3])):
        cost[v] += [(t["model_seconds"] or 0, t["completion_tokens"] or 0) for r in x.values() for t in r["steps"]]
for v in NAMES:
    print("  %-15s" % v, "  ".join("%s %d (%.1f%%)" % (k, total[v][k], 100 * total[v][k] / n) for k in ("right", "silent", "failed", "harness_error") if total[v][k] or k != "harness_error"))
for v, x in cost.items():
    print("  %-15s %d replies, mean %.0f s and %.0f tokens" % (v, len(x), sum(t[0] for t in x) / max(1, len(x)), sum(t[1] for t in x) / max(1, len(x))))


def sign(c):
    less, more = sum(v < 0 for v in c.values()), sum(v > 0 for v in c.values())
    return less, more, min(1.0, 2 * sum(comb(less + more, i) for i in range(min(less, more) + 1)) / 2 ** (less + more)) if less + more else 1.0


for (v, k), c in diff.items():
    print("  plain against %-14s questions with fewer %s answers %d, with more %d, p = %.4f" % ((v + ":", k) + sign(c)))
print("  against no steps: mended", sum(c for (x, y), c in moved.items() if y == "right" != x), "broken", sum(c for (x, y), c in moved.items() if x == "right" != y))
P, L, Z = total["checks + plain"], total["checks + list"], total["no steps"]
less, more, p = sign(diff["no steps", "silent"])
one = less > more and p < 0.05 and P["right"] >= Z["right"]
two, three = P["silent"] - L["silent"] <= 0.02 * n, L["right"] - P["right"] <= 0.02 * n
print("1. against no steps: %s   2. silent errors against the list: %s   3. right answers against the list: %s" % tuple("yes" if x else "NO" for x in (one, two, three)))
print("PASSES" if whole and one and two and three else "does not pass" if whole else "NOT COMPLETE")
