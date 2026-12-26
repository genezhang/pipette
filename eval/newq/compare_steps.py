#!/usr/bin/env python3
"""What the steps mend and break. python3 newq/compare_steps.py --questions Q.jsonl --saved RECORDS.jsonl [--saved-arm A] DIR [--names]

--names lists the questions that change (only for the practice set)."""
import argparse, collections, json, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import outcome  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__)
ap.add_argument("--questions", required=True)
ap.add_argument("--saved", required=True)
ap.add_argument("--saved-arm")
ap.add_argument("dir")
ap.add_argument("--names", action="store_true")
a = ap.parse_args()
rows = lambda p: [json.loads(x) for x in open(p, encoding="utf-8")]
Q = {q["id"]: q for q in rows(a.questions)}
S = {r["id"]: r for r in rows(a.saved) if a.saved_arm in (None, r["arm"])}
C, B = ({r["id"]: r for r in rows(os.path.join(a.dir, n + ".jsonl"))} for n in ("checks", "both"))
ids = [i for i in B if i in C]
O = {i: [outcome(Q[i], x[i]) for x in (S, C, B)] for i in ids}
n = len(ids)
for k, name in enumerate(("no steps", "checks", "checks + coverage")):
    print("%-18s" % name, "  ".join("%s %d (%.1f%%)" % (o, c, 100 * c / n) for o in ("right", "silent", "failed") for c in [sum(v[k] == o for v in O.values())]))
for x, y, t in ((0, 1, "checks"), (1, 2, "coverage"), (0, 2, "both")):
    m = collections.Counter((v[x], v[y]) for v in O.values() if v[x] != v[y])
    print("%-9s" % t, {"%s -> %s" % k: c for k, c in m.items()})
    if a.names:
        for i, v in O.items():
            if v[x] != v[y] and t != "both":
                print("     ", i, v[x], "->", v[y], B[i].get("how") if t == "coverage" else (C[i].get("first_check") or {}).get("status"))
print("coverage step:", dict(collections.Counter(r.get("how", "not asked") for r in B.values())))
bad = [i for i in ids if C[i]["same_query"] and O[i][0] != O[i][1]]
print("same query but another outcome under the checks (should be 0):", len(bad), bad if a.names else "")
sec = [s["model_seconds"] or 0 for r in B.values() for s in r["steps"]]
print("coverage calls %d, mean %.0f s, mean tokens out %.0f; checks calls %d" % (len(sec), sum(sec) / max(1, len(sec)), sum(s["completion_tokens"] or 0 for r in B.values() for s in r["steps"]) / max(1, len(sec)), sum(len(r["steps"]) for r in C.values())))
