#!/usr/bin/env python3
"""Load the pilot's two databases into a PostgreSQL 17 server, one database each.

    python3 ../pg_scratch.py start DIR [--port N]
    python3 -I load.py --dumps PILOT_DIR/dumps --host DIR --port N [--only pilot_subs]

`--dumps` holds what dump.sh wrote: pilot_odoo.sql.gz, pilot_subs.sql.gz and SHA256SUMS. The files are checked
against the sums, then fed to psql as a role that can log in, owns only the database being loaded and is not a
superuser (pilot_loader). An existing database of the same name is replaced. Each database gets the time zone UTC,
so a program sees the same values on every machine. Needs no Odoo and no extension.

The other scripts of the evaluation find the databases by name (--dbname pilot_odoo, --dbname pilot_subs).
"""
import argparse
import gzip
import hashlib
import os
import subprocess
import sys
import time

LOADER = "pilot_loader"
DBS = ("pilot_odoo", "pilot_subs")


def psql(env, db, sql, role=None):
    cmd = ["psql", "-X", "-q", "-At", "-v", "ON_ERROR_STOP=1", "-d", db, "-c", sql] + (["-U", role] if role else [])
    p = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if p.returncode:
        sys.exit("psql: " + p.stderr.strip())
    return p.stdout.strip()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dumps", required=True)
    ap.add_argument("--only", default="", help="comma list of database names")
    for f in ("host", "port", "user"):
        ap.add_argument("--" + f, default=os.environ.get("PG" + f.upper()))
    a = ap.parse_args()
    env = dict(os.environ)
    for k, v in (("PGHOST", a.host and (os.path.abspath(a.host) if os.path.isdir(a.host) else a.host)), ("PGPORT", a.port),
                 ("PGUSER", a.user)):
        if v:
            env[k] = v
    with open(os.path.join(a.dumps, "SHA256SUMS")) as f:
        sums = {line.split()[1].lstrip("./"): line.split()[0] for line in f}
    if psql(env, "postgres", "select 1 from pg_roles where rolname = '%s'" % LOADER) != "1":
        psql(env, "postgres", "create role %s login nosuperuser nocreatedb nocreaterole noreplication" % LOADER)
    only = set(filter(None, a.only.split(",")))
    for db in DBS:
        if only and db not in only:
            continue
        path, t0 = os.path.join(a.dumps, db + ".sql.gz"), time.time()
        with open(path, "rb") as f:
            if hashlib.sha256(f.read()).hexdigest() != sums[db + ".sql.gz"]:
                sys.exit("%s does not match SHA256SUMS" % path)
        psql(env, "postgres", 'drop database if exists "%s"' % db)
        psql(env, "postgres", "create database \"%s\" owner %s encoding 'UTF8' locale 'C' template template0" % (db, LOADER))
        psql(env, "postgres", "alter database \"%s\" set timezone to 'UTC'" % db)
        psql(env, db, "alter schema public owner to %s" % LOADER)
        p = subprocess.Popen(["psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-d", db, "-U", LOADER], env=env,
                             stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        try:
            with gzip.open(path, "rb") as f:
                while chunk := f.read(1 << 20):
                    p.stdin.write(chunk)
        except BrokenPipeError:
            pass
        _, err = p.communicate()
        if p.returncode:
            sys.exit("%s: %s" % (db, err.decode().strip()[-800:]))
        psql(env, db, "analyze")
        print("%-12s %4s tables, %8s rows, %5s, %.0f s" % (
            db, psql(env, db, "select count(*) from pg_tables where schemaname = 'public'"),
            psql(env, db, "select sum(reltuples)::bigint from pg_class where relkind = 'r' and relnamespace = 'public'::regnamespace"),
            psql(env, db, "select pg_size_pretty(pg_database_size(current_database()))"), time.time() - t0))


if __name__ == "__main__":
    main()
