#!/usr/bin/env python3
"""The test of WORDS.md: which questions, and what came out.

  python3 words_test.py --score DIR_OF_SCORE_PY --questions Q.jsonl --pick OUT.jsonl [--from PILOT.jsonl]
  python3 words_test.py --score DIR_OF_SCORE_PY --questions Q.jsonl --before RUN1 RUN2 [--after RUN1 RUN2]

`score.py` is that of eval/newq (branch eval/new-questions). Groups come from the reference queries and the questions' words, not from results."""
import argparse, json, re, sys

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--score", required=True); ap.add_argument("--questions", required=True)
ap.add_argument("--pick"); ap.add_argument("--from", dest="src")
ap.add_argument("--before", nargs="+", default=[]); ap.add_argument("--after", nargs="+", default=[])
a = ap.parse_args()
sys.path.insert(0, a.score)
from score import outcome, same_rows  # noqa: E402

rows = lambda p: [json.loads(x) for x in open(p, encoding="utf-8")]
Q = {q["id"]: q for q in rows(a.questions) if q["dbname"] == "pilot_odoo"}
asks = lambda q: q["question"].split("Return these columns")[0]
gold = lambda q: q["gold_sql"]
no_services = lambda q: re.search(r"type *<> *'service'|type *= *'consu'|<> *'Services'", gold(q))
G = {i for i, q in Q.items() if no_services(q) and re.search(r"\bgoods\b", asks(q), re.I)}
C = {i for i, q in Q.items() if re.search("categor", q["question"].split("Return these columns")[-1], re.I)}
A = {i for i, q in Q.items() if re.search(r"a\.name *->> *'en_US' *(=|in\b)", gold(q), re.I)}
T = {i for i, q in Q.items() if re.search(r"src *= *5 and ml\.dst *= *10|src *= *10|dst *= *10", gold(q), re.I)}
K = {i for i, q in Q.items() if re.search(r"product_template", gold(q)) or re.search(r"\bgoods\b", asks(q), re.I)} - G - C - A - T
GROUPS = {"goods": G, "category names": C, "account names": A, "transfers": T, "controls": K}
ALL = set().union(*GROUPS.values())

if a.pick:
    lines = [x for x in open(a.src or a.questions, encoding="utf-8") if json.loads(x)["id"] in ALL]
    open(a.pick, "w", encoding="utf-8").writelines(lines)
    print(len(lines), {k: len(v) for k, v in GROUPS.items()})
    print({k: sorted(v) for k, v in GROUPS.items()})
    sys.exit()

number = re.compile(r"-?\d+(\.\d+)?$")


def kind(q, rec):
    """right, label (every number, and the number of rows, as in the reference; only text or the order differs), content, or failed"""
    o = outcome(q, rec)
    if o != "silent":
        return o
    g, r = q["gold_rows"], rec["turns"][-1]["rows"]
    if not g or len(g) != len(r) or len(g[0]) != len(r[0]):
        return "content"
    num = lambda t: [j for j in range(len(t[0])) if any(c is not None and number.match(str(c)) for c in (x[j] for x in t))]
    m, n = num(g), num(r)
    if not m or len(m) != len(n):
        return "content"
    money = [m.index(c - 1) + 1 for c in q["money"] if c - 1 in m]
    return "label" if same_rows([[x[j] for j in m] for x in g], [[x[j] for j in n] for x in r], False, money) else "content"


def table(name, runs):
    R = [{r["id"]: r for r in rows(p)} for p in runs]
    K_ = {i: [kind(Q[i], r[i]) if i in r else "missing" for r in R] for i in ALL}
    print("\n" + name)
    for g, ids in GROUPS.items():
        c = [k for i in ids for k in K_[i]]
        print("  %-15s %3d answers" % (g, len(c)), {x: c.count(x) for x in ("right", "content", "label", "failed", "missing") if x in c})
    return K_


b = table("before", a.before)
if a.after:
    f = table("after", a.after)
    print("\nchanged (before -> after)")
    for g, ids in GROUPS.items():
        for i in sorted(ids):
            if sorted(b[i]) != sorted(f[i]):
                print("  %-15s %-14s %s -> %s" % (g, i, ", ".join(b[i]), ", ".join(f[i])))
