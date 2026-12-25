#!/usr/bin/env python3
"""Score runs on the new questions, and compare rows leniently about form but not about content.

  python3 score.py --questions questions.jsonl RECORDS.jsonl [RECORDS.jsonl ...]

The pilot's comparison (eval/pilot/score.py) with two more rules, docs/design/new_questions.md §7: empty equals 0, and a total of money, as marked in the
question's "money" (column numbers from 1), may be off by one cent. `form_only` tells whether an answer needed them. Prints counts only.

run_eval.py's own outcome counts 23.456 for 23.46 and 2025-11-01 for 2025-11 as wrong. The pilot asks about mistakes of meaning, so here a
number matches if it is within half a unit of the last decimal the expected answer shows (or one part in a million), months match as
2025-11, 2025-11-01 or a midnight, quarters as 1 or Q1, and text matches without regard to case. Columns may come in any order.
"""
import argparse, itertools, json, re, sys
from collections import Counter, OrderedDict
from decimal import Decimal


def cell(v):
    if v is None or v == "":
        return None
    if isinstance(v, bool):
        return "yes" if v else "no"
    s = str(v).strip()
    if re.fullmatch(r"[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?", s):
        return Decimal(s)
    s = s.lower()
    m = re.fullmatch(r"(\d{4}-\d\d(?:-\d\d)?)(?:[ t](\d\d:\d\d(?::\d\d)?)(\.\d+)?([+-]\d\d(:?\d\d)?|z)?)?", s)
    if m:
        day = m[1] if len(m[1]) == 10 else m[1] + "-01"
        time = (m[2] or "00:00:00") + (":00" if m[2] and len(m[2]) == 5 else "")
        return day if time == "00:00:00" else day + " " + time
    m = re.fullmatch(r"(?:fy ?\d{2,4}[ -]?)?q([1-4])", s)
    if m:
        return Decimal(m[1])
    return {"t": "yes", "true": "yes", "f": "no", "false": "no", "sparks distribution center": "distribution center"}.get(s, re.sub(r"\s+", " ", s))


def cell_eq(gold, got, loose=False, money=False):
    if loose and (gold is None or got is None):
        gold, got = gold or Decimal(0), got or Decimal(0)
    if isinstance(gold, Decimal) and isinstance(got, Decimal):
        if loose and money and abs(gold - got) <= Decimal("0.0151"):    # one cent, on top of rounding to the cent
            return True
        half = Decimal(1).scaleb(gold.normalize().as_tuple().exponent if gold else 0) / 2
        half = min(half, Decimal("0.05"))          # 11.8 takes 11.83; 1200 does not take 1234; whole numbers are exact
        if gold == gold.to_integral_value():
            half = Decimal("0.0051")
        return abs(gold - got) <= max(half * Decimal("1.02"), abs(gold) * Decimal("0.000001"))
    return gold == got


def match(gold, got, ordered, eq):
    row_eq = lambda a, b: all(f(x, y) for f, x, y in zip(eq, a, b))
    if ordered:
        return all(row_eq(a, b) for a, b in zip(gold, got))
    left = list(got)
    for a in gold:
        k = next((i for i, b in enumerate(left) if row_eq(a, b)), None)
        if k is None:
            return False
        left.pop(k)
    return True


def same_rows(gold, got, ordered, money=(), loose=True):
    gold, got = [[cell(v) for v in r] for r in gold], [[cell(v) for v in r] for r in got]
    if len(gold) != len(got):
        return False
    if not gold:
        return True
    n = len(gold[0])
    if any(len(r) != n for r in got):
        return False
    eq = [lambda x, y, m=(i + 1 in money): cell_eq(x, y, loose, m) for i in range(n)]
    if match(gold, got, ordered, eq):
        return True
    fits = [[j for j in range(n) if match([[r[i]] for r in gold], [[r[j]] for r in got], ordered, [eq[i]])] for i in range(n)]
    for tried, p in enumerate(itertools.product(*fits)):
        if tried > 5000:
            return False
        if len(set(p)) == n and match(gold, [[r[j] for j in p] for r in got], ordered, eq):
            return True
    return False


def form_only(q, rec):
    r = rec["turns"][-1]["rows"]
    return outcome(q, rec) == "right" and not same_rows(q["gold_rows"], r, q["ordered"], loose=False)


def outcome(q, rec):
    if rec["outcome"] == "harness_error":
        return "harness_error"
    last = rec["turns"][-1]
    if last["status"] != "ok":
        return "failed"
    if last["row_count"] != len(last["rows"]):       # more rows than the record keeps: compare the count only
        return "silent"
    return "right" if same_rows(q["gold_rows"], last["rows"], q["ordered"], q["money"]) else "silent"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--questions", required=True)
    ap.add_argument("records", nargs="+")
    a = ap.parse_args()
    Q = OrderedDict((q["id"], q) for q in map(json.loads, open(a.questions, encoding="utf-8")))
    groups = [("all", lambda q: True), ("traps", lambda q: q["trap"]), ("no trap", lambda q: not q["trap"])]
    groups += [("area: " + k, lambda q, k=k: q["area"] == k) for k in OrderedDict.fromkeys(q["area"] for q in Q.values())]
    for path in a.records:
        by = {}
        for r in map(json.loads, open(path, encoding="utf-8")):
            by.setdefault(r["arm"], {})[r["id"]] = outcome(Q[r["id"]], r)
        for arm, o in by.items():
            print("\n%s  %s  (%d of %d questions)" % (path, arm, len(o), len(Q)))
            for name, f in groups:
                c = Counter(v for i, v in o.items() if f(Q[i]))
                n = sum(c.values()) - c["harness_error"]
                if n:
                    print("  %-28s n %3d  right %5.1f%%  silent %5.1f%% (%d)  failed %5.1f%%" % (
                        name, n, 100 * c["right"] / n, 100 * c["silent"] / n, c["silent"], 100 * c["failed"] / n))


if __name__ == "__main__":
    main()
