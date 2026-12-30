#!/usr/bin/env python3
"""FRESH.md: the second look with the note against the one without, on questions nobody had read when the rule was written. Counts only, unless --ids.

  python3 newq/fresh_test.py QUESTIONS RESULTS [--ids]     RESULTS holds {sql,pip}_{first,look,note}_r{1,2}
"""
import collections, json, math, os, re, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import outcome, same_rows  # noqa: E402

REAL = ("content", "failed")
number = re.compile(r"-?\d+(\.\d+)?$")
rows = lambda p: {r["id"]: r for r in map(json.loads, open(p))} if os.path.exists(p) else {}


def kind(q, rec):
    """right, failed, content (a silent error), or label: the numbers are right and in full, the names, their order or a column beside them is not."""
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
    return "label" if same_rows([[x[j] for j in m] for x in g], [[x[j] for j in n] for x in r], False, []) else "content"


def sign(a, b):
    n = a + b
    return min(1.0, 2 * sum(math.comb(n, k) for k in range(min(a, b) + 1)) / 2 ** n) if n else 1.0


def verdict(before, after, runs):
    """The rule's word for the answers that got a note, both languages together."""
    real, left = sum(v in REAL for v in before.values()), sum(v in REAL for v in after.values())
    spoiled = sum(after[k] in REAL and before[k] not in REAL for k in before)
    if spoiled > max(1, (len(before) - real) // 20):
        return "does harm"
    if real < 8:
        return "second run needed" if runs == 1 else "undecided on the gain, no harm"
    return "helps on new questions" if 3 * (real - left) >= real else "no clear gain"


def main():
    Q, R, ids = rows(sys.argv[1]), sys.argv[2], "--ids" in sys.argv
    runs = 2 if os.path.exists(R + "/pip_note_r2/both.jsonl") else 1
    before, after, final = {}, {}, {}
    for lang in ("sql", "pip"):
        for r in range(1, runs + 1):
            first, look, note = (rows("%s/%s_%s_r%d/%s.jsonl" % (R, lang, s, r, f)) for s, f in (("first", "records"), ("look", "both"), ("note", "both")))
            assert set(first) == set(look) == set(Q) and set(note) <= set(Q), (lang, r, len(first), len(look), len(note))
            for i, q in Q.items():
                k = (lang, i, r)
                final[k] = [kind(q, first[i]), kind(q, look[i]), kind(q, note.get(i, look[i]))]
                if i in note:
                    before[k], after[k] = final[k][1:]
    print("rule: %s (%d run%s)" % (verdict(before, after, runs), runs, "s"[: runs - 1]))
    count = lambda ks, d: dict(collections.Counter(d(k) for k in ks))
    for lang in ("sql", "pip", None):
        ks, all_ = [k for k in before if lang in (None, k[0])], [k for k in final if lang in (None, k[0])]
        print("\n%s: %d answers" % ({"sql": "SQL", "pip": "Pipette", None: "both"}[lang], len(all_)))
        for n, w in enumerate(("first answers", "second look", "with the note")):
            print("  %-14s %s" % (w, count(all_, lambda k: final[k][n])))
        up, down = sum(before[k] in REAL and after[k] not in REAL for k in ks), sum(after[k] in REAL and before[k] not in REAL for k in ks)
        print("  noted %d: real errors %d -> %d, mended %d, spoiled %d, p = %.3f" % (len(ks), sum(before[k] in REAL for k in ks), sum(after[k] in REAL for k in ks), up, down, sign(up, down)))
    for n, w in ((1, "without"), (2, "with")):
        bad = lambda lang, i: sum(final[lang, i, r][n] in REAL for r in range(1, runs + 1))
        a, b = sum(bad("pip", i) < bad("sql", i) for i in Q), sum(bad("pip", i) > bad("sql", i) for i in Q)
        print("\n%s the note, questions where Pipette has fewer real errors %d, more %d, p = %.3f" % (w, a, b, sign(a, b)))
    for k in sorted(before) if ids else ():
        if before[k] != after[k]:
            print(" ", k, before[k], "->", after[k])


if __name__ == "__main__":
    main()
