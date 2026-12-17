#!/usr/bin/env python3
"""Executor: run one SQL query on the fixture database through psql.

Contract (the same for every executor): the query text arrives on stdin, one
JSON object is printed on stdout, and the exit status is 0 whenever that object
was printed.

    {"status": "ok", "columns": [...], "rows": [[...]], "notes": [...]}
    {"status": "error", "diagnostic": "..."}

Cell values are JSON strings as the server prints them, or null for SQL NULL.

The query runs inside BEGIN TRANSACTION READ ONLY ... ROLLBACK with a statement
timeout. Exactly one statement is accepted, and psql backslash commands are
refused, so the text cannot leave the transaction.

Connection: libpq environment (PGHOST, PGPORT, PGDATABASE, PGUSER).
Timeout: PIPETTE_EVAL_STATEMENT_TIMEOUT_MS (default 15000).
"""
import csv
import io
import json
import os
import re
import subprocess
import sys

NULL = "␀NULL␀"          # how psql is told to print NULL; cannot be confused with ''
MAX_ROWS = 20000


def scan(sql):
    """Return (statements, has_backslash): split on top-level ';' and report any
    backslash outside a quoted string or comment (psql would read it as a meta-command)."""
    parts, cur, i, n = [], [], 0, len(sql)
    backslash = False
    while i < n:
        c = sql[i]
        two = sql[i:i + 2]
        if two == "--":
            j = sql.find("\n", i)
            j = n if j < 0 else j
            cur.append(sql[i:j])
            i = j
        elif two == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if sql[j:j + 2] == "/*":
                    depth, j = depth + 1, j + 2
                elif sql[j:j + 2] == "*/":
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            cur.append(sql[i:j])
            i = j
        elif c in "'\"":
            j = i + 1
            while j < n:
                if sql[j] == c:
                    if sql[j:j + 2] == c + c:
                        j += 2
                        continue
                    break
                j += 1
            cur.append(sql[i:j + 1])
            i = j + 1
        elif c == "$":
            m = re.match(r"\$([A-Za-z_][A-Za-z_0-9]*)?\$", sql[i:])
            if m:
                tag = m.group(0)
                j = sql.find(tag, i + len(tag))
                j = n if j < 0 else j + len(tag)
                cur.append(sql[i:j])
                i = j
            else:
                cur.append(c)
                i += 1
        elif c == ";":
            parts.append("".join(cur))
            cur = []
            i += 1
        else:
            if c == "\\":
                backslash = True
            cur.append(c)
            i += 1
    parts.append("".join(cur))

    def blank(s):
        s = re.sub(r"--[^\n]*", "", s)
        s = re.sub(r"/\*.*?\*/", "", s, flags=re.S)
        return not s.strip()
    return [p for p in parts if not blank(p)], backslash


def run(sql, env=None, timeout_ms=None):
    env = dict(env if env is not None else os.environ)
    if timeout_ms is None:
        timeout_ms = int(env.get("PIPETTE_EVAL_STATEMENT_TIMEOUT_MS", "15000"))
    stmts, backslash = scan(sql)
    if not stmts:
        return {"status": "error", "diagnostic": "empty query"}
    if len(stmts) > 1:
        return {"status": "error",
                "diagnostic": "expected exactly one SQL statement, got %d" % len(stmts)}
    if backslash:
        return {"status": "error",
                "diagnostic": "backslash outside a string literal is not allowed (psql meta-commands are disabled)"}
    script = ("SET statement_timeout = %d;\nBEGIN TRANSACTION READ ONLY;\n%s\n;\nROLLBACK;\n"
              % (timeout_ms, stmts[0].strip()))
    cmd = ["psql", "-X", "-q", "--csv", "-v", "ON_ERROR_STOP=1", "-P", "null=" + NULL, "-f", "-"]
    try:
        p = subprocess.run(cmd, input=script, env=env, capture_output=True, text=True,
                           timeout=timeout_ms / 1000.0 + 30)
    except subprocess.TimeoutExpired:
        return {"status": "error", "diagnostic": "executor timed out waiting for psql"}
    except FileNotFoundError:
        return {"status": "error", "diagnostic": "psql not found on PATH"}
    if p.returncode != 0:
        # The database's message, verbatim apart from psql's "psql:<stdin>:N: " location prefix.
        diag = re.sub(r"^psql:<stdin>:\d+: ", "", p.stderr.strip(), flags=re.M)
        return {"status": "error", "diagnostic": diag or "psql exited with status %d" % p.returncode}
    out = p.stdout
    if not out.strip("\n"):
        return {"status": "error", "diagnostic": "the statement returned no result set (is it a SELECT?)"}
    rd = list(csv.reader(io.StringIO(out)))
    columns, rows = rd[0], rd[1:]
    notes = []
    if len(rows) > MAX_ROWS:
        return {"status": "error",
                "diagnostic": "result has %d rows; the limit is %d" % (len(rows), MAX_ROWS)}
    # A one-column row holding '' is printed as an empty line, which the csv module reads as no cells.
    rows = [[None if v == NULL else v for v in (r or [""])] for r in rows]
    if p.stderr.strip():
        notes.append(p.stderr.strip())
    return {"status": "ok", "columns": columns, "rows": rows, "notes": notes}


def main():
    sys.stdout.write(json.dumps(run(sys.stdin.read())) + "\n")


if __name__ == "__main__":
    main()
