#!/usr/bin/env python3
"""Executor: run one Pipette program on the database with `pipette run`.

Same contract as sql_psql.py: the program on stdin, one JSON object on stdout.
`pipette run` checks the program, runs its probes and its SQL in one read-only
snapshot, and withholds the rows when a check fails on the data. Anything but an
answer becomes the diagnostic the model sees: the rejected span with its message,
candidates and fixes, or the failed check with its row count.

Binary: $PIPETTE_BIN, else `pipette` on PATH. $PIPETTE_RUN_FLAGS: extra flags for
`pipette run` (an arm sets `--observe-nulls` there). Catalog: converted from the schema file
$PIPETTE_EVAL_SCHEMA, else fixture/schema.json. Connection: PGHOST, PGPORT,
PGDATABASE, PGUSER. Timeout: PIPETTE_EVAL_STATEMENT_TIMEOUT_MS (default 15000).

A program ending in `readings` is scored on its primary (first) reading, whether the readings
agree or differ; the verdict and the difference are returned as `readings` for the flag metrics
(ambiguity_report.py). A program ending in `fork` has one answer per branch: it is scored on the
branch named by $PIPETTE_EVAL_BRANCH (a question's `branch`) and is otherwise refused, since the
question asks for one answer.
"""
import getpass
import json
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pipette_catalog  # noqa: E402

MAX_ROWS = 20000


def conninfo():
    env = os.environ
    parts = {
        "host": env.get("PGHOST", "127.0.0.1"),
        "port": env.get("PGPORT", "5432"),
        "dbname": env.get("PGDATABASE", "postgres"),
        "user": env.get("PGUSER") or getpass.getuser(),
        "options": "-c statement_timeout=%s" % env.get("PIPETTE_EVAL_STATEMENT_TIMEOUT_MS", "15000"),
    }
    return " ".join("%s='%s'" % (k, v.replace("\\", "\\\\").replace("'", "\\'")) for k, v in parts.items())


def excerpt(src, span):
    if not span or span[0] >= len(src):
        return ""
    return src[span[0]:max(span[1], span[0] + 1)].strip()


def diagnostic(src, out):
    lines = []
    for d in out.get("diagnostics", []):
        if d.get("severity") != "error":
            continue
        at = excerpt(src, d.get("span"))
        lines.append("error [%s]%s: %s" % (d["kind"], " at `%s`" % at if at else "", d["message"]))
        if d.get("candidates"):
            lines.append("  did you mean: " + ", ".join(d["candidates"]))
        for f in d.get("fixes", []):
            lines.append("  fix: " + (f if isinstance(f, str) else json.dumps(f)))
    for f in out.get("failures", []):
        at = excerpt(src, f.get("span"))
        lines.append("check failed on the data [%s]%s: %s" % (f["kind"], " at `%s`" % at if at else "", f["message"]))
        for x in f.get("fixes", []):
            lines.append("  fix: " + x)
    if out.get("error"):
        lines.append("database error: " + out["error"])
    return "\n".join(lines) or "the program produced no answer (status %s)" % out.get("status")


# An answer that looks like nothing matched (the runner's own judgement), and a filter value the
# column does not hold but another place does: the harness asks once whether that is the answer.
SHAPES = ("empty_answer", "null_answer", "zero_answer", "null_column", "zero_column")
EXPLAINS = ("value_absent", "value_elsewhere", "value_range")


def answer_feedback(observations):
    """{"kind": what prompted it, "notes": what the data says}, or None."""
    kinds = [o["kind"] for o in observations]
    shape = next((k for k in kinds if k in SHAPES), None)
    kind = shape or ("value_elsewhere" if "value_elsewhere" in kinds else None)
    if not kind:
        return None
    notes = [o["message"] for o in observations if o["kind"] in SHAPES + EXPLAINS]
    return {"kind": kind, "notes": notes}


def main():
    src = sys.stdin.read()
    path = pipette_catalog.catalog_file(pipette_catalog.load())
    try:
        p = subprocess.run(
            [pipette_catalog.BIN, "run", *os.environ.get("PIPETTE_RUN_FLAGS", "").split(),
             "--conn", conninfo(), "--catalog", path,
             "--max-rows", str(MAX_ROWS)],
            input=src, capture_output=True, text=True, timeout=120)
    except (OSError, subprocess.TimeoutExpired) as e:
        print(json.dumps({"status": "error", "diagnostic": "pipette: %s" % e}))
        return
    finally:
        os.unlink(path)
    try:
        out = json.loads(p.stdout)
    except ValueError:
        print(json.dumps({"status": "error", "diagnostic": "pipette: " + (p.stderr or p.stdout).strip()[:2000]}))
        return
    branches = out.get("branches") or []
    readings = out.get("readings")
    extra = {}
    if branches:
        if readings and readings.get("verdict") in ("agree", "differ"):
            chosen = branches[0]
            extra["readings"] = {k: readings[k] for k in ("verdict", "primary", "counts", "differences")
                                 if k in readings}
            # Every reading's answer, for scoring whether the readings cover the intended ones.
            extra["readings"]["rows"] = {b["name"]: b.get("rows", []) for b in branches}
        elif readings:
            # A reading did not run: the model sees each failed reading's reason.
            parts = ["reading '%s': %s" % (b["name"], diagnostic(src, b)) for b in branches
                     if b.get("status") != "ok"]
            print(json.dumps({"status": "error", "diagnostic": "\n".join(parts)}))
            return
        else:
            want = os.environ.get("PIPETTE_EVAL_BRANCH")
            chosen = next((b for b in branches if b["name"] == want), None) if want else None
            if chosen is None:
                print(json.dumps({"status": "error", "diagnostic":
                                  "the question asks for one answer, and a fork returns one per branch: return one "
                                  "result (or `readings`, when the question has more than one meaning)"}))
                return
            if chosen.get("status") != "ok":
                print(json.dumps({"status": "error", "diagnostic": diagnostic(src, chosen)}))
                return
        answer = chosen
    else:
        if out.get("status") != "ok":
            print(json.dumps({"status": "error", "diagnostic": diagnostic(src, out)}))
            return
        answer = out
    notes = [o["message"] for o in answer.get("observations", [])]
    feedback = answer_feedback(answer.get("observations", []))
    notes += [o["message"] for o in out.get("observations", []) if o.get("kind") == "readings_agree"
              and answer is not out]
    if readings and readings.get("verdict") == "differ":
        notes.append("the readings differ on this data (%s); scored on the primary reading '%s'" % (
            ", ".join("%s: %d rows" % (c["name"], c["rows"]) for c in readings["counts"]),
            readings["primary"]))
    if answer.get("truncated"):
        notes.append("truncated at %d of %d rows" % (MAX_ROWS, answer.get("row_count", 0)))
    if feedback:
        extra["feedback"] = feedback
    print(json.dumps(dict({"status": "ok", "columns": [c["name"] for c in answer.get("columns", [])],
                           "rows": answer.get("rows", []), "notes": notes,
                           "sql": answer.get("sql")}, **extra)))


if __name__ == "__main__":
    main()
