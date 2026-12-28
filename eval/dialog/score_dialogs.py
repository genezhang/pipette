#!/usr/bin/env python3
"""Score dialog runs (docs/design/dialog.md §4, "What we count").

  python3 dialog/score_dialogs.py --dialogs D.json RUN.jsonl [RUN.jsonl ...]

The last step states its form and is compared as the pilot's questions are (pilot/score.py). An earlier step does not, so there only what the
reference must show counts (`need`: the columns both independent answers have): the answer may have more columns, round differently, name a
category with or without its path, and show nothing for 0. The verdict `form` is for the same content in another form: a share as a fraction,
a month for its last day, whole numbers, rows of zeros left out, or only the columns the step newly asks for (`ask`). It is not wrong and is
listed apart. The people or sessions who sort the `silent` ones may find more of these, such as buckets as rows or ties at a cut.
"""
import argparse, collections, itertools, json, os, sys
from decimal import Decimal

sys.path.insert(1, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "pilot"))
from score import cell, cell_eq, same_rows  # noqa: E402


def loose(v):
    v = cell(v)
    return Decimal(0) if v is None else v.rsplit(" / ", 1)[-1] if isinstance(v, str) else v


def eq(a, b):
    return cell_eq(a, b) or cell_eq(b, a)


def eq_form(a, b):
    """Also the same in another form: a month for its last day, a figure of 10 or more in whole numbers."""
    if eq(a, b):
        return True
    if isinstance(a, str) and isinstance(b, str):
        return len(a) == len(b) == 10 and b[7:] == "-01" and a[:8] == b[:8] and a[4] == a[7] == "-"
    return isinstance(a, Decimal) and isinstance(b, Decimal) and abs(a) >= 10 and b == b.to_integral_value() and abs(a - b) <= Decimal("0.5")


def rows_match(a, b, same=eq):
    left = list(b)
    for x in a:
        k = next((i for i, y in enumerate(left) if all(map(same, x, y))), None)
        if k is None:
            return False
        left.pop(k)
    return True


def with_percent(got):
    """The answer with a copy times 100 of every column that can be a share."""
    share = [j for j in range(len(got[0])) if all(isinstance(r[j], Decimal) and abs(r[j]) <= 2 for r in got) and any(r[j] for r in got)]
    return [r + [r[j] * 100 for j in share] for r in got]


def no_zero_rows(rows):
    """Without the rows that only say that there was nothing."""
    return [r for r in rows if any(v for v in r if isinstance(v, Decimal)) or not any(isinstance(v, Decimal) for v in r)]


def covers(need, got, form=False):
    """Every column of `need` is in `got`, for the same rows in any order."""
    need, got = [[loose(v) for v in r] for r in need], [[loose(v) for v in r] for r in got]
    if form and len(need) != len(got):
        need, got = no_zero_rows(need), no_zero_rows(got)
    if len(need) != len(got):
        return False
    if not need:
        return True
    same = eq_form if form else eq
    if form:
        got = with_percent(got)
    fits = [[j for j in range(len(got[0])) if rows_match([[r[i]] for r in need], [[r[j]] for r in got], same)] for i in range(len(need[0]))]
    for tried, p in enumerate(itertools.product(*fits)):
        if tried > 5000:
            break
        if len(set(p)) == len(p) and rows_match(need, [[r[j] for j in p] for r in got], same):
            return True
    return False


def verdict(d, r):
    """right, form (the same content in another form, or without columns the step does not ask for again), silent or failed"""
    if r["outcome"] == "failed":
        return "failed"
    ref, rows = d["steps"][r["step"] - 1]["ref"], r["rows"]
    if r["step"] == len(d["steps"]):
        if same_rows(ref["final"], rows, ref["ordered"]):
            return "right"
        wide = bool(rows) and bool(ref["final"]) and len(rows[0]) != len(ref["final"][0])
        return "form" if not wide and covers(ref["final"], rows, form=True) else "silent"
    if any(covers(n, rows) for n in ref["need"]):
        return "right"
    # `ask` is for an answer that leaves columns out, not for one that has them wrong
    asked = [n for n in ref["ask"] if rows and len(rows[0]) < len(ref["need"][0][0])]
    return "form" if any(covers(n, rows, form=True) for n in ref["need"] + asked) else "silent"


def expected(D, mode):
    plain = [d for d in D.values() if d["kind"] in ("add", "parts")]
    return {(d["id"], len(d["steps"])) for d in plain} if mode == "once" else {(d["id"], n) for d in D.values() for n in range(1, len(d["steps"]) + 1)}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dialogs", required=True)
    ap.add_argument("runs", nargs="+")
    a = ap.parse_args()
    D = {d["id"]: d for d in json.load(open(a.dialogs, encoding="utf-8"))}
    for f in a.runs:
        R = [json.loads(x) for x in open(f, encoding="utf-8")]
        keys = collections.Counter((r["id"], r["step"]) for r in R)
        if set(keys) != expected(D, R[0]["mode"]) or max(keys.values()) > 1:
            raise SystemExit("%s is not complete: %d answers" % (f, len(R)))
        c, wrong = collections.defaultdict(collections.Counter), []
        for r in R:
            d = D[r["id"]]
            v = verdict(d, r)
            last = r["step"] == len(d["steps"])
            if r["mode"] != "once":
                for m in d["steps"][r["step"] - 1]["chances"]:
                    c["chance " + m][v] += 1
            c["all steps"][v] += 1
            c["last step" if last else "earlier steps"][v] += 1
            c["step %d" % r["step"]][v] += 1
            if last:
                c["last step, " + ("plain" if d["kind"] in ("add", "parts") else d["kind"])][v] += 1
                c["last step, kind " + d["kind"]][v] += 1
            if v != "right":
                wrong.append("%s/%d %s" % (r["id"], r["step"], v))
        print("==", os.path.basename(f), len(R))
        for k in sorted(c):
            print("  %-24s" % k, dict(c[k]))
        print("  ", ", ".join(wrong))


if __name__ == "__main__":
    main()
