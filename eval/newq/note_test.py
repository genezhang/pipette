#!/usr/bin/env python3
"""NOTE.md: the second look with the note against the saved one, on the answers that get a note. Reads kinds made by the practice scorer.

  python3 newq/note_test.py KINDS.json     {"checks": {"id/run": kind}, "saved": {...}, "note": {...}, "marks": {"id/run": [name]}, "how": {...}}
"""
import collections, json, math, sys

REAL = ("content", "failed")


def sign(a, b):
    n = a + b
    return min(1.0, 2 * sum(math.comb(n, k) for k in range(min(a, b) + 1)) / 2 ** n) if n else 1.0


def result(saved, note):
    """(real errors with the note, answers spoiled, the rule's word)."""
    assert set(saved) == set(note) and len(saved) == 77, "not the 77 answers"
    real, spoiled = sum(v in REAL for v in note.values()), sum(note[k] in REAL and saved[k] not in REAL for k in saved)
    return real, spoiled, "fails" if real > 15 or spoiled > 2 else "passes" if real <= 11 else "helps, not enough"


def main():
    d = json.load(open(sys.argv[1]))
    s, n = d["saved"], d["note"]
    print("before the look", dict(collections.Counter(d["checks"].values())), "\nwithout the note", dict(collections.Counter(s.values())), "\nwith the note   ", dict(collections.Counter(n.values())))
    print("real errors %d, spoiled %d: %s" % result(s, n))
    by = collections.defaultdict(int)
    for k in s:
        by[k.split("/")[0]] += (s[k] in REAL) - (n[k] in REAL)
    up, down = sum(v > 0 for v in by.values()), sum(v < 0 for v in by.values())
    print("questions better %d, worse %d, p = %.3f" % (up, down, sign(up, down)))
    for m in sorted({x for v in d["marks"].values() for x in v}):
        ks = [k for k in s if m in d["marks"][k]]
        print("%-16s %d answers, real errors %d -> %d, spoiled %d" % (m, len(ks), sum(s[k] in REAL for k in ks), sum(n[k] in REAL for k in ks), sum(n[k] in REAL and s[k] not in REAL for k in ks)))
    print("what the look did", dict(collections.Counter(d["how"].values())))
    for k in sorted(s):
        if s[k] != n[k]:
            print(" ", k, s[k], "->", n[k], d["marks"][k])


if __name__ == "__main__":
    main()
