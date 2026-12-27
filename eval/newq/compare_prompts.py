#!/usr/bin/env python3
"""Two second looks after the same first answers: which leaves fewer silent errors? Prints counts only.

  python3 newq/compare_prompts.py --questions Q.jsonl --saved-arm A --run SAVED.jsonl DIR_A DIR_B [--run ...]

Per question, the silently wrong answers over all runs after A and after B, and a two-sided sign test over the questions that differ."""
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
sign = lambda x, y: min(1.0, 2 * sum(comb(x + y, i) for i in range(min(x, y) + 1)) / 2 ** (x + y)) if x + y else 1.0
diff, right, moved, cost = collections.Counter(), collections.Counter(), collections.defaultdict(collections.Counter), collections.defaultdict(list)
for k, (saved, da, db) in enumerate(a.run, 1):
    first = {r["id"]: r for r in rows(saved) if r["arm"] == a.saved_arm}
    after = [{r["id"]: r for r in rows(os.path.join(d, "both.jsonl"))} for d in (da, db)]
    print("run %d, missing" % k, [len(set(Q) - set(x)) for x in after])
    for name, x in zip("AB", after):
        c = collections.Counter(outcome(Q[i], x[i]) for i in x)
        print("  %s  " % name, "  ".join("%s %d (%.1f%%)" % (o, c[o], 100 * c[o] / len(x)) for o in ("right", "silent", "failed")), " how", dict(collections.Counter(r.get("how", "not asked") for r in x.values())))
        for i in x:
            moved[name][outcome(Q[i], first[i]) + " -> " + outcome(Q[i], x[i])] += 1
            cost[name].append((sum(s["model_seconds"] or 0 for s in x[i]["steps"]), sum(s["completion_tokens"] or 0 for s in x[i]["steps"])))
    for i in set(after[0]) & set(after[1]):
        o = [outcome(Q[i], x[i]) for x in after]
        diff[i] += (o[0] == "silent") - (o[1] == "silent")
        right[i] += (o[0] == "right") - (o[1] == "right")
for name in "AB":
    n = len(cost[name])
    print(name, {t: c for t, c in moved[name].items() if len(set(t.split(" -> "))) > 1}, "| per answer %.0f s, %.0f tokens" % tuple(sum(v[j] for v in cost[name]) / n for j in (0, 1)))
fa, fb = sum(v < 0 for v in diff.values()), sum(v > 0 for v in diff.values())
print("fewer silent errors after A: %d questions, after B: %d, p = %.4f; right answers, A against B: %+d" % (fa, fb, sign(fa, fb), sum(right.values())))
