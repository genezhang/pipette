#!/usr/bin/env python3
"""Load the LiveSQLBench-Base-Full v1 PostgreSQL dumps into the scratch cluster, one database each.

    eval "$(python3 bird/setup_bird.py env ROOT)"
    python3 -I livesql/load.py --dumps DIR/bird-interact-full-dumps [--only solar_panel] [--prefix ls_]

The dumps are the benchmark's per-table SQL files (from its Google Drive archive, with
init-databases_postgresql.sh). That script is not run: this file reads its table list (as text)
and does what it does: one database per <db>_template folder, UTF8, the hstore and citext
extensions, text search configuration english, and each table's file in the script's order.

The files are untrusted SQL. Each is fed to psql (-X, no psqlrc) as a role that can log in, owns
only the database being loaded and is not a superuser (livesql_loader), so whatever a file holds
cannot run programs, read files or touch another database. Statements that need more (ALTER ...
OWNER TO the dump's role, GRANTs to it) fail and are counted, not fatal. The extensions are made
by the superuser before loading, as the official script does.

Writes a JSON report: per database, the files loaded, psql errors (first few kept), tables and rows.
The data is CC BY-SA 4.0: never commit it.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import time

LOADER = "livesql_loader"


def psql(args, sql=None, env=None, file=None, db=None):
    cmd = ["psql", "-X", "-v", "ON_ERROR_STOP=0", "-q", "-At"] + args
    if db:
        cmd += ["-d", db]
    if file:
        cmd += ["-f", file]
    else:
        cmd += ["-c", sql]
    return subprocess.run(cmd, capture_output=True, text=True, env=env or os.environ)


def mapping(script):
    text = open(script, encoding="utf-8").read()
    return {m.group(1): m.group(2).split()
            for m in re.finditer(r'\["([a-z0-9_]+)_template"\]="([^"]*)"', text)}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dumps", required=True, help="the bird-interact-full-dumps directory")
    ap.add_argument("--prefix", default="ls_")
    ap.add_argument("--only", default="", help="comma list of database names")
    ap.add_argument("--report", default="")
    a = ap.parse_args()
    maps = mapping(os.path.join(a.dumps, "init-databases_postgresql.sh"))
    if not maps:
        raise SystemExit("no table lists found in init-databases_postgresql.sh")
    only = set(filter(None, a.only.split(",")))
    su = dict(os.environ)
    if psql([], "select 1 from pg_roles where rolname = '%s'" % LOADER, db="postgres").stdout.strip() != "1":
        p = psql([], "create role %s login nosuperuser nocreatedb nocreaterole noreplication" % LOADER, db="postgres")
        if p.returncode:
            raise SystemExit(p.stderr)
    report = {}
    for db, tables in sorted(maps.items()):
        if only and db not in only:
            continue
        name = a.prefix + db
        folder = os.path.join(a.dumps, db + "_template")
        t0 = time.time()
        psql([], 'drop database if exists "%s"' % name, db="postgres")
        for sql in ('create database "%s" owner %s encoding \'UTF8\' template template0' % (name, LOADER),):
            p = psql([], sql, db="postgres")
            if p.returncode:
                raise SystemExit(p.stderr)
        for sql in ("create extension if not exists hstore", "create extension if not exists citext",
                    'alter database "%s" set default_text_search_config = \'pg_catalog.english\'' % name,
                    'alter database "%s" set timezone to \'UTC\'' % name,
                    "alter schema public owner to %s" % LOADER):
            p = psql([], sql, db=name)
            if p.returncode:
                raise SystemExit("%s: %s" % (sql, p.stderr))
        env = dict(su, PGUSER=LOADER)
        env.pop("PGPASSWORD", None)
        errors, loaded, missing = [], 0, []
        for t in tables:
            f = os.path.join(folder, t + ".sql")
            if not os.path.isfile(f):
                missing.append(t)
                continue
            p = psql([], env=env, file=f, db=name)
            loaded += 1
            for line in p.stderr.splitlines():
                if "ERROR" in line:
                    errors.append("%s: %s" % (t, line.strip()[:200]))
        q = psql([], "select count(*), coalesce(sum(n_live_tup), 0) from pg_stat_user_tables", db=name)
        psql([], "analyze", db=name)
        n_tab, _ = (q.stdout.strip().split("|") + ["", ""])[:2]
        rows = psql([], "select sum((xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %I.%I', schemaname, relname), false, true, '')))[1]::text::bigint) from pg_tables where schemaname = 'public'", db=name).stdout.strip()
        report[db] = {"database": name, "files": loaded, "missing_files": missing, "errors": len(errors),
                      "first_errors": [e for e in errors if 'role "root" does not exist' not in e][:20],
                      "owner_errors": sum('role "root" does not exist' in e for e in errors), "tables": int(n_tab or 0), "rows": int(rows or 0),
                      "seconds": round(time.time() - t0, 1)}
        print("%s: %d files, %d tables, %s rows, %d errors (%.0f s)"
              % (db, loaded, report[db]["tables"], rows, len(errors), time.time() - t0), flush=True)
    if a.report:
        with open(a.report, "w") as f:
            json.dump(report, f, indent=1)
    print("report:", a.report or "(not written)")


if __name__ == "__main__":
    main()
