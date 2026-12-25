#!/usr/bin/env python3
"""Check that every table and column a description names exists in the loaded database.

    python3 describe_check.py descriptions/odoo.md [conn flags]

Reads the markdown tables under headings of the form "### `table_name`": the first cell of each row holds
one or more column names in backticks.
"""
import argparse
import os
import re
import sys

sys.path.insert(1, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import pg_scratch  # noqa: E402


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("file")
    ap.add_argument("--complete", action="store_true", help="also require every column of these tables to be described")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    out = pg_scratch.psql(pg_scratch.conn_env(a), "select table_name, column_name from information_schema.columns "
                          "where table_schema = 'public'").stdout
    real = {}
    for line in out.splitlines():
        t, c = line.split("|")
        real.setdefault(t, set()).add(c)
    table, bad, seen = None, [], {}
    for line in open(a.file, encoding="utf-8"):
        if line.startswith("#"):
            m = re.match(r"### `(\w+)`", line)
            table = m and m.group(1)
            if table:
                seen[table] = set()
                if table not in real:
                    bad.append("no table " + table)
        elif table and line.startswith("| `"):
            for c in re.findall(r"`(\w+)`", line.split("|")[1]):
                seen[table].add(c)
                if c not in real.get(table, ()):
                    bad.append("no column %s.%s" % (table, c))
    if a.complete:
        bad += ["not described: %s.%s" % (t, c) for t in real for c in sorted(real[t] - seen.get(t, set()))]
    print("%d tables, %d columns described; %d problems" % (len(seen), sum(map(len, seen.values())), len(bad)))
    print("\n".join(bad))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
