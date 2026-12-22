#!/usr/bin/env python3
"""Flag metrics for an ambiguity question set (docs/design/fork_and_save.md §5).

The questions are run_eval.py's format with one more field, `ambiguous`: true for a question with
two readings that give different answers on the data, false for a control with one reading. The
records are one run's records.jsonl. For the answer each question ended with (its last turn):

- flagged: the share of ambiguous questions answered with `readings` whose answers differ;
- covered: the share of ambiguous questions flagged whose answers include the answer of every
  intended reading (run_eval.py records which intended readings some answer matched);
- noticed: the share of ambiguous questions answered with `readings` at all (they may agree);
- false flags: the share of controls answered with `readings` at all;
- primary accuracy: questions answered correctly, scored on the primary reading as run_eval.py
  scores them, for ambiguous questions and controls separately.

    python3 ambiguity_report.py --questions Q.jsonl --records results/<run>/records.jsonl [--arm A]
"""
import argparse
import json
import sys

CORRECT = ("correct_first_try", "correct_after_repair")


def last_answer(rec):
    """The last turn that returned an answer, or None."""
    for t in reversed(rec.get("turns", [])):
        if t.get("status") == "ok":
            return t
    return None


def report(questions, records, arm=None):
    amb = {q["id"]: bool(q.get("ambiguous")) for q in questions}
    nreadings = {q["id"]: len(q.get("readings") or []) or 2 for q in questions}
    rows = {True: [], False: []}
    harness_errors = 0
    for r in records:
        if arm and r.get("arm") != arm:
            continue
        if r["id"] not in amb:
            continue
        if r["outcome"] == "harness_error":     # the model backend failed: not a model outcome
            harness_errors += 1
            continue
        t = last_answer(r)
        rd = (t or {}).get("readings") or {}
        verdict = rd.get("verdict")
        covered = len(rd.get("covered", [])) >= nreadings.get(r["id"], 2) and verdict == "differ"
        rows[amb[r["id"]]].append((r["outcome"] in CORRECT, verdict, covered))

    def share(xs, f):
        return (sum(1 for x in xs if f(x)), len(xs))

    out = {
        "ambiguous": len(rows[True]),
        "controls": len(rows[False]),
        "flagged": share(rows[True], lambda x: x[1] == "differ"),
        "noticed": share(rows[True], lambda x: x[1] is not None),
        "covered": share(rows[True], lambda x: x[2]),
        "false_flags": share(rows[False], lambda x: x[1] is not None),
        "primary_accuracy_ambiguous": share(rows[True], lambda x: x[0]),
        "primary_accuracy_controls": share(rows[False], lambda x: x[0]),
    }
    if harness_errors:
        out["harness_errors"] = harness_errors
    missing = sorted(set(amb) - {r["id"] for r in records if not arm or r.get("arm") == arm})
    if missing:
        out["not_run"] = len(missing)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--questions", required=True)
    ap.add_argument("--records", required=True)
    ap.add_argument("--arm")
    a = ap.parse_args()
    with open(a.questions) as f:
        questions = [json.loads(l) for l in f if l.strip()]
    with open(a.records) as f:
        records = [json.loads(l) for l in f if l.strip()]
    r = report(questions, records, a.arm)
    for k, v in r.items():
        if isinstance(v, tuple):
            n, d = v
            print("%-28s %4d / %-4d %5.1f%%" % (k, n, d, 100.0 * n / d if d else 0.0))
        else:
            print("%-28s %4d" % (k, v))
    json.dump(r, sys.stderr)
    sys.stderr.write("\n")


if __name__ == "__main__":
    main()
