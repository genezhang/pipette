#!/usr/bin/env python3
"""PostgreSQL cluster holding the BIRD Mini-Dev databases (PostgreSQL edition).

    python3 bird/setup_bird.py start ROOT [--port 54330]   # initdb if needed; data in ROOT/pg, socket in ROOT/sock
    python3 bird/setup_bird.py load  ROOT DUMP             # (re)create database `bird`, load BIRD_dev.sql, ANALYZE
    python3 bird/setup_bird.py env   ROOT                  # print `export PG...` lines
    python3 bird/setup_bird.py stop  ROOT
    python3 bird/setup_bird.py reader ROOT                 # create the role model queries run as

Model-written queries should run as `pipette_reader` (run_eval.py --db-user pipette_reader): a
login role that is not a superuser and can only read (pg_read_all_data, read-only by default).
A read-only transaction alone does not stop a superuser's COPY ... TO PROGRAM, which runs a
shell command on the server's machine.

ROOT needs about 4 GB. The server listens on a unix socket only. The dump is a
plain pg_dump (tables, COPY data, constraints, sequences); it is fed to psql as
data and nothing else from the download is executed. Its objects are owned by a
role `xiaolongli`, which `load` creates (NOLOGIN) so that the dump loads without
errors. All 11 BIRD databases land in one schema, `public`; build_bird.py splits
them into per-database schema files.
"""
import argparse
import getpass
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
import pg_scratch            # noqa: E402

DEFAULT_PORT = 54330
DB = "bird"
DUMP_OWNER = "xiaolongli"


def paths(root):
    root = os.path.abspath(root)
    return os.path.join(root, "pg"), os.path.join(root, "sock")


def conn_env(root, port, dbname=DB):
    return dict(os.environ, PGHOST=paths(root)[1], PGPORT=str(port), PGDATABASE=dbname,
                PGUSER=getpass.getuser())


def start(root, port):
    pgdata, sock = paths(root)
    if len(sock) > 90:
        sys.exit("socket directory path too long for a unix socket (max ~90 chars): " + sock)
    os.makedirs(sock, exist_ok=True)
    if not os.path.exists(os.path.join(pgdata, "PG_VERSION")):
        subprocess.run([pg_scratch.pg_bin("initdb"), "-D", pgdata, "-A", "trust", "-E", "UTF8",
                        "--locale=C", "-U", getpass.getuser()], check=True, stdout=subprocess.DEVNULL)
    st = subprocess.run([pg_scratch.pg_bin("pg_ctl"), "-D", pgdata, "status"], capture_output=True)
    if st.returncode != 0:
        # fsync off: the cluster is rebuilt from the dump, never repaired.
        opts = ("-c listen_addresses='' -c unix_socket_directories='%s' -c port=%d -c fsync=off "
                "-c shared_buffers=1GB -c max_wal_size=8GB -c maintenance_work_mem=512MB "
                "-c work_mem=64MB" % (sock, port))
        subprocess.run([pg_scratch.pg_bin("pg_ctl"), "-D", pgdata, "-l", os.path.join(root, "server.log"),
                        "-o", opts, "-w", "start"], check=True, stdout=subprocess.DEVNULL)
    env = conn_env(root, port, "postgres")
    for _ in range(100):
        if pg_scratch.psql(env, "select 1", check=False).returncode == 0:
            return
        time.sleep(0.2)
    sys.exit("server did not come up; see %s/server.log" % root)


def load(root, port, dump):
    start(root, port)
    admin = conn_env(root, port, "postgres")
    if pg_scratch.psql(admin, "select 1 from pg_roles where rolname = '%s'" % DUMP_OWNER).stdout.strip() != "1":
        pg_scratch.psql(admin, 'create role "%s" nologin' % DUMP_OWNER)
    pg_scratch.psql(admin, 'drop database if exists "%s"' % DB)
    pg_scratch.psql(admin, 'create database "%s"' % DB)
    env = conn_env(root, port)
    t0 = time.time()
    p = subprocess.run(["psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-f", os.path.abspath(dump)],
                       env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    if p.returncode != 0:
        sys.exit("loading the dump failed:\n" + p.stderr[-3000:])
    if p.stderr.strip():
        print(p.stderr.strip(), file=sys.stderr)
    # The dump indexes no foreign-key column. Without an index a per-row lookup through
    # a relationship scans the child table once per parent row, so every such column gets
    # one, as a real database would have; it speeds up every arm alike.
    ddl = pg_scratch.psql(env, """
        SELECT format('CREATE INDEX IF NOT EXISTS %I ON %I.%I (%s)',
                      left('fkidx_' || r.relname || '_' || c.conname, 60), n.nspname, r.relname,
                      (SELECT string_agg(quote_ident(a.attname), ', ' ORDER BY k.ord)
                       FROM unnest(c.conkey) WITH ORDINALITY k(attnum, ord)
                       JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum))
        FROM pg_constraint c
        JOIN pg_class r ON r.oid = c.conrelid
        JOIN pg_namespace n ON n.oid = r.relnamespace
        WHERE c.contype = 'f' AND n.nspname = 'public'""").stdout
    for stmt in ddl.splitlines():
        if stmt.strip():
            pg_scratch.psql(env, stmt)
    pg_scratch.psql(env, "analyze")
    n = pg_scratch.psql(env, "select count(*) from pg_tables where schemaname = 'public'").stdout.strip()
    size = pg_scratch.psql(env, "select pg_size_pretty(pg_database_size(current_database()))").stdout.strip()
    print("loaded %s tables into database %s (%s) in %.0f s; analyzed" % (n, DB, size, time.time() - t0))


READER = "pipette_reader"


def reader(root, port):
    """A least-privilege role for model-written queries: can log in and read every table, nothing else."""
    start(root, port)
    admin = conn_env(root, port, "postgres")
    if pg_scratch.psql(admin, "select 1 from pg_roles where rolname = '%s'" % READER).stdout.strip() != "1":
        pg_scratch.psql(admin, 'create role "%s" login nosuperuser nocreatedb nocreaterole noreplication' % READER)
    pg_scratch.psql(admin, 'grant pg_read_all_data to "%s"' % READER)
    pg_scratch.psql(admin, 'alter role "%s" set default_transaction_read_only = on' % READER)
    print("role %s: login, read-only, member of pg_read_all_data" % READER)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("start", "stop", "env", "load", "reader"):
        s = sub.add_parser(name)
        s.add_argument("root")
        if name == "load":
            s.add_argument("dump", help="path of MINIDEV_postgresql/BIRD_dev.sql")
        s.add_argument("--port", type=int, default=DEFAULT_PORT)
    a = ap.parse_args()
    pgdata, sock = paths(a.root)
    if a.cmd == "start":
        start(a.root, a.port)
        print("started; connect with: psql -h %s -p %d -d %s" % (sock, a.port, DB))
    elif a.cmd == "stop":
        subprocess.run([pg_scratch.pg_bin("pg_ctl"), "-D", pgdata, "-m", "fast", "-w", "stop"], check=False,
                       stdout=subprocess.DEVNULL)
    elif a.cmd == "env":
        print("export PGHOST=%s PGPORT=%d PGDATABASE=%s PGUSER=%s" % (sock, a.port, DB, getpass.getuser()))
    elif a.cmd == "load":
        load(a.root, a.port, a.dump)
    elif a.cmd == "reader":
        reader(a.root, a.port)


if __name__ == "__main__":
    main()
