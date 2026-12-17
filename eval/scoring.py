"""Result comparison for execution accuracy. Standard library only.

The rule (also stated in README.md):

* Column NAMES are ignored; only values count.
* The result must have the same number of columns and rows as the gold result.
  An extra or missing column is a mismatch: every question says what to return.
* Column ORDER is not significant. A result matches if some permutation of its
  columns makes it equal to the gold result. (No question in the suite asks for
  a particular column order.)
* Row order is significant only when the question is marked `ordered`.
  Otherwise rows are compared as a multiset (duplicates count).
* A question marked `"compare": "set"` is compared as a SET of rows instead:
  duplicates and row order do not count, and the two results need not have the
  same number of rows, only the same distinct rows. (This is how the BIRD
  benchmark scores, and its gold queries were written against that rule.)
* Values are normalised before comparison:
    - NULL equals only NULL;
    - anything that parses as a number is compared as a number after rounding
      to 6 decimal places (so 12, 12.0 and 12.0000001 are equal);
    - 't'/'f'/'true'/'false' are booleans;
    - a timestamp with zero fractional seconds or a zero UTC offset equals the same
      timestamp without them ('2010-07-19 14:01:36.0', '2010-07-19 14:01:36+00');
      SQLite and PostgreSQL print the same value these two ways;
    - a timestamp at midnight equals the plain date ('2024-03-01 00:00:00' and
      '2024-03-01');
    - other text is compared exactly, after stripping surrounding whitespace.
* A question may set `"float_tolerance": T` (relative, e.g. 1e-5). A number in the
  result that is within T of a number in the gold result then counts as that
  number, unless both are printed as integers (so ids and counts stay exact).
  This is for databases whose columns are `real`: a sum over float4 values
  carries 6-7 significant digits and depends on the order of summation, so two
  correct queries (or one query under two plans) differ in the 7th digit, far
  above the 6th decimal place for a large value.
"""
import bisect
import re
from collections import Counter
from decimal import Decimal, InvalidOperation, ROUND_HALF_EVEN

_NUM = re.compile(r"^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$")
_MIDNIGHT = re.compile(r"^(\d{4}-\d\d-\d\d)[ T]00:00:00(\.0+)?([+-]00(:?00)?|Z)?$")
_TIMESTAMP = re.compile(r"^(\d{4}-\d\d-\d\d)[ T](\d\d:\d\d:\d\d)(\.0+)?([+-]00(:?00)?|Z)?$")
_Q = Decimal("0.000001")
MAX_PERMUTATIONS = 5000


def canon(v):
    if v is None:
        return ("null",)
    if isinstance(v, bool):
        return ("b", v)
    s = str(v).strip()
    if _NUM.match(s):
        try:
            d = Decimal(s).quantize(_Q, rounding=ROUND_HALF_EVEN)
            if d == 0:
                d = abs(d)
            return ("n", str(d))
        except InvalidOperation:
            pass
    low = s.lower()
    if low in ("t", "true"):
        return ("b", True)
    if low in ("f", "false"):
        return ("b", False)
    m = _TIMESTAMP.match(s)
    if m and not _MIDNIGHT.match(s):
        return ("s", m.group(1) + " " + m.group(2))
    m = _MIDNIGHT.match(s)
    if m:
        return ("s", m.group(1))
    return ("s", s)


_INT = re.compile(r"^[+-]?\d+$")


def _num(v):
    s = "" if v is None or isinstance(v, bool) else str(v).strip()
    if not _NUM.match(s):
        return None
    try:
        return float(s), bool(_INT.match(s)), v
    except (ValueError, OverflowError):
        return None


def snap_to_gold(gold_rows, got_rows, tol):
    """Apply a relative tolerance by rewriting numbers, so that the exact comparison can follow.
    Gold numbers within the tolerance of each other become one representative; each number of
    got_rows becomes the nearest representative when it is within the tolerance. Two numbers that
    are both printed as integers are never merged. Returns (gold_rows, got_rows)."""
    def close(a, b):
        return not (a[1] and b[1]) and abs(a[0] - b[0]) <= tol * max(abs(a[0]), abs(b[0]))
    reps, to_rep = [], {}
    for n in sorted({n for n in (_num(v) for r in gold_rows for v in r) if n}, key=lambda n: (n[0], str(n[2]))):
        if reps and close(reps[-1], n):
            to_rep[n[2]] = reps[-1][2]
        else:
            reps.append(n)
    if not reps:
        return gold_rows, got_rows
    keys = [n[0] for n in reps]

    def snap(v):
        n = _num(v)
        if not n:
            return v
        i = bisect.bisect_left(keys, n[0])
        best = min((reps[j] for j in (i - 1, i) if 0 <= j < len(reps)), key=lambda g: abs(g[0] - n[0]))
        return best[2] if close(best, n) else v
    return ([[to_rep.get(v, v) if isinstance(v, str) else v for v in r] for r in gold_rows],
            [[snap(v) for v in r] for r in got_rows])


def canon_rows(rows):
    return [tuple(canon(v) for v in r) for r in rows]


def compare(gold_rows, got_rows, ordered, as_set=False, float_tolerance=None):
    """Return (equal, reason). Rows are lists of raw cell values."""
    if float_tolerance:
        gold_rows, got_rows = snap_to_gold(gold_rows, got_rows, float_tolerance)
    g, x = canon_rows(gold_rows), canon_rows(got_rows)
    if as_set:
        ordered = False
        bad = [r for r in x if g and len(r) != len(g[0])]
        if bad:
            return False, "column count %d, expected %d" % (len(bad[0]), len(g[0]))
        g, x = list(set(g)), list(set(x))
        if len(g) != len(x):
            return False, "%d distinct rows, expected %d" % (len(x), len(g))
    elif len(g) != len(x):
        return False, "row count %d, expected %d" % (len(x), len(g))
    if not g:
        return True, "both empty"
    ncol = len(g[0])
    if any(len(r) != ncol for r in x):
        return False, "column count %d, expected %d" % (len(x[0]), ncol)

    def sig(rows, j):
        col = [r[j] for r in rows]
        return tuple(col) if ordered else frozenset(Counter(col).items())
    gsig = [sig(g, j) for j in range(ncol)]
    xsig = [sig(x, j) for j in range(ncol)]
    cands = [[j for j in range(ncol) if xsig[j] == gsig[i]] for i in range(ncol)]
    if any(not c for c in cands):
        return False, "values differ"
    target = g if ordered else Counter(g)
    tried = [0]

    def search(i, used, perm):
        if tried[0] > MAX_PERMUTATIONS:
            return False
        if i == ncol:
            tried[0] += 1
            permuted = [tuple(r[j] for j in perm) for r in x]
            return permuted == target if ordered else Counter(permuted) == target
        for j in cands[i]:
            if j not in used:
                if search(i + 1, used | {j}, perm + [j]):
                    return True
        return False
    if search(0, frozenset(), []):
        return True, "match"
    return False, "values differ"
