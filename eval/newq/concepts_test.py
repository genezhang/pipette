#!/usr/bin/env python3
"""CONCEPTS.md: real errors with and without the business views, per language. Prints counts and question ids.

  python3 newq/concepts_test.py [first|look] [RUNS, default 12]"""
import collections, json, math, os, re, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fresh_test import kind  # noqa: E402

B = "/mnt/cargo-sd/pipette-bird/"
VIEWS = re.compile(r"\b(order_sales_lines|invoiced_sales_lines|showroom_sales_lines|ledger_lines|stock_changes|stock_on_hand_today|customer_invoices|supplier_bills|purchase_lines)\b")
load = lambda *ps: {r["id"]: r for p in ps for r in map(json.loads, open(p, encoding="utf-8"))}


def sign(a, b):
    n = a + b
    return min(1.0, 2 * sum(math.comb(n, k) for k in range(min(a, b) + 1)) / 2 ** n) if n else 1.0


def word(new, old, p):
    return "no gain" if new >= old else "worth building" if new <= 0.75 * old and p < 0.05 else "unclear"


def main():
    step = sys.argv[1] if len(sys.argv) > 1 else "look"
    runs = sys.argv[2] if len(sys.argv) > 2 else "12"
    f = "both.jsonl" if step == "look" else "records.jsonl"
    Q = {i: dict(q, money=q.get("money") or []) for i, q in load(B + "concepts/questions_sql.jsonl").items()}
    C = B + "concepts/results/"
    sides = {"SQL": ([load(B + "sampled/results/%s_r%s/%s" % (step, r, f)) for r in runs], [load(C + "sql_%s_r%s/%s" % (step, r, f)) for r in runs]),
             "Pipette": ([load(B + "pipsampled/results/%s_r%s/%s" % (step, r, f), C + "base_%s_r%s/%s" % (step, r, f)) for r in runs], [load(C + "pip_%s_r%s/%s" % (step, r, f)) for r in runs])}
    for lang, (old, new) in sides.items():
        for part, ids in (("all", list(Q)), ("the 77", [i for i in Q if re.match(r"f[a-d]-", i)]), ("the 119", [i for i in Q if not re.match(r"f[a-d]-", i)])):
            k = [{i: [kind(Q[i], x[i]) for x in side] for i in ids} for side in (old, new)]
            c = [collections.Counter(v for vs in s.values() for v in vs) for s in k]
            bad = lambda vs: sum(v in ("content", "failed") for v in vs)
            worse, better = [i for i in ids if bad(k[1][i]) > bad(k[0][i])], [i for i in ids if bad(k[1][i]) < bad(k[0][i])]
            a, b = [sum(map(bad, s.values())) for s in k]
            print("%s, %s: real errors %d without, %d with, of %d; fewer on %d questions, more on %d, p = %.3f; %s" % (lang, part, a, b, len(ids) * len(new), len(better), len(worse), sign(len(better), len(worse)), dict(without=dict(c[0]), withviews=dict(c[1]))))
            if part == "all":
                print("  WORD:", word(b, a, sign(len(better), len(worse))), "| better:", *better, "| worse:", *worse)
                u = collections.Counter((bool(VIEWS.search(x[i]["turns"][-1].get("query") or "")), v in ("content", "failed")) for x_, x in enumerate(new) for i in ids for v in [k[1][i][x_]])
                print("  answers with a view: %d, real errors %d; without: %d, real errors %d" % (u[True, True] + u[True, False], u[True, True], u[False, True] + u[False, False], u[False, True]))


if __name__ == "__main__":
    main()
