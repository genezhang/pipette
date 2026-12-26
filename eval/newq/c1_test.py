#!/usr/bin/env python3
"""The test of C1 (docs/design/new_questions.md §7). Prints counts only.

  python3 newq/c1_test.py --questions Q.jsonl --saved-arm A --run SAVED.jsonl DIR [--run SAVED.jsonl DIR ...] [--to-audit FILE]

Per question, the silently wrong answers over all runs, with both steps and with neither, and a two-sided sign test over the questions that differ.
C1 holds if p < 0.05 for fewer silent errors and the right answers are not fewer. Also given without questions where the versions differ only in a label:
an answer that is wrong, but right once every text cell is left out. --to-audit writes the ids of all questions with a wrong answer in any version."""
import argparse, collections, json, os, re, sys
from math import comb

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import cell, outcome  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--questions", required=True)
ap.add_argument("--saved-arm", required=True)
ap.add_argument("--run", nargs=2, action="append", required=True)
ap.add_argument("--to-audit")
a = ap.parse_args()
rows = lambda p: [json.loads(x) for x in open(p, encoding="utf-8")]
Q = {q["id"]: q for q in rows(a.questions)}


def sign(x, y):
    n = x + y
    return min(1.0, 2 * sum(comb(n, i) for i in range(min(x, y) + 1)) / 2**n) if n else 1.0


def no_text(rs):
    text = lambda v: isinstance(cell(v), str) and not re.match(r"\d{4}-\d\d", str(v))
    return [["-" if text(v) else v for v in r] for r in rs]


def label_only(q, rec):
    last = dict(rec["turns"][-1])
    if outcome(q, rec) != "silent":
        return False
    return outcome(dict(q, gold_rows=no_text(q["gold_rows"])), dict(rec, turns=[dict(last, rows=no_text(last["rows"]))])) == "right"


silent, right, label, wrong = (collections.defaultdict(int) for _ in range(4))
VERSIONS = ("no steps", "checks", "checks + coverage")
for k, (saved, d) in enumerate(a.run, 1):
    arms = [{r["id"]: r for r in rows(saved) if r["arm"] == a.saved_arm}] + [{r["id"]: r for r in rows(os.path.join(d, n + ".jsonl"))} for n in ("checks", "both")]
    missing = [len(set(Q) - set(x)) for x in arms]
    print("run %d" % k, "" if not any(missing) else "NOT COMPLETE, missing %s" % missing)
    for v, x in zip(VERSIONS, arms):
        c = collections.Counter(outcome(Q[i], x[i]) for i in x if i in Q)
        n = sum(c.values())
        print("  %-18s" % v, "  ".join("%s %d (%.1f%%)" % (o, c[o], 100 * c[o] / n) for o in ("right", "silent", "failed", "harness_error") if c[o] or o != "harness_error"))
    for i in set(arms[0]) & set(arms[2]) & set(Q):
        o = [outcome(Q[i], x[i]) for x in arms]
        silent[i] += (o[2] == "silent") - (o[0] == "silent")
        right[i] += (o[2] == "right") - (o[0] == "right")
        wrong[i] += any(x != "right" for x in o)
        if o[0] != o[2] and any(label_only(Q[i], arms[j][i]) for j in (0, 2)):
            label[i] += 1


def test(name, ids):
    fewer, more = sum(silent[i] < 0 for i in ids), sum(silent[i] > 0 for i in ids)
    p, net = sign(fewer, more), sum(right[i] for i in ids)
    print("%s: %d questions, fewer silent errors %d, more %d, p = %.4f, right answers %+d: %s"
          % (name, len(ids), fewer, more, p, net, "HOLDS" if fewer > more and p < 0.05 and net >= 0 else "does not hold"))


test("C1", list(silent))
test("C1 without label-only differences", [i for i in silent if not label[i]])
for area in sorted({q["category"] for q in Q.values()}):
    test("  " + area, [i for i in silent if Q[i]["category"] == area])
print("questions with a wrong answer in any version:", sum(1 for i in wrong if wrong[i]))
if a.to_audit:
    json.dump(sorted(i for i in wrong if wrong[i]), open(a.to_audit, "w"))
