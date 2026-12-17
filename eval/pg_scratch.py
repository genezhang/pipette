#!/usr/bin/env python3
"""Throwaway PostgreSQL cluster for the eval, and the shared connection settings.

    python3 pg_scratch.py start DIR [--port 54329]   # initdb if needed, start on a unix socket
    python3 pg_scratch.py load  [conn flags]         # (re)create the database and load the fixture
    python3 pg_scratch.py env   DIR [--port N]       # print `export PG...` lines for a started cluster
    python3 pg_scratch.py stop  DIR

The cluster listens on a unix socket in DIR only (listen_addresses=''), so it
cannot collide with, or be reached from, anything else on the machine.

Connection settings everywhere in this directory are the libpq ones: the flags
--host/--port/--dbname/--user, falling back to PGHOST/PGPORT/PGDATABASE/PGUSER.
--host is a socket directory or a TCP host name, so the same scripts can point at
any PostgreSQL-compatible server.
"""
import argparse
import getpass
import glob
import os
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PORT = 54329
DEFAULT_DB = "pipette_eval"


def pg_bin(name):
    """Locate a server binary (initdb, pg_ctl): $PG_BIN, PATH, then the Debian layout."""
    cands = []
    if os.environ.get("PG_BIN"):
        cands.append(os.path.join(os.environ["PG_BIN"], name))
    w = shutil.which(name)
    if w:
        cands.append(w)
    cands += sorted(glob.glob("/usr/lib/postgresql/*/bin/" + name), reverse=True)
    for c in cands:
        if os.access(c, os.X_OK):
            return c
    sys.exit("cannot find %s: set PG_BIN to the PostgreSQL bin directory" % name)


def add_conn_args(p):
    g = p.add_argument_group("database connection (libpq; defaults from PG* env)")
    g.add_argument("--host", default=os.environ.get("PGHOST"),
                   help="socket directory or TCP host [PGHOST]")
    g.add_argument("--port", default=os.environ.get("PGPORT"), help="[PGPORT]")
    g.add_argument("--dbname", default=os.environ.get("PGDATABASE", DEFAULT_DB), help="[PGDATABASE]")
    g.add_argument("--user", default=os.environ.get("PGUSER"), help="[PGUSER]")
    g.add_argument("--scratch", metavar="DIR",
                   help="shortcut: use the scratch cluster in DIR (sets host and port)")


def conn_env(args, base=None):
    """Environment for a child that talks to the database (psql, an executor)."""
    env = dict(base if base is not None else os.environ)
    host, port = args.host, args.port
    if getattr(args, "scratch", None):
        host = os.path.abspath(args.scratch)
        port = port or str(DEFAULT_PORT)
    for k, v in (("PGHOST", host), ("PGPORT", port), ("PGDATABASE", args.dbname), ("PGUSER", args.user)):
        if v:
            env[k] = str(v)
    env.setdefault("PGCONNECT_TIMEOUT", "10")
    return env


def describe(env):
    return "host=%s port=%s dbname=%s user=%s" % tuple(
        env.get(k, "(default)") for k in ("PGHOST", "PGPORT", "PGDATABASE", "PGUSER"))


def psql(env, sql=None, file=None, dbname=None, check=True):
    cmd = ["psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-At"]
    if dbname:
        cmd += ["-d", dbname]
    if file:
        cmd += ["-f", file]
    else:
        cmd += ["-c", sql]
    p = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if check and p.returncode != 0:
        raise RuntimeError("psql failed (%s): %s" % (describe(env), p.stderr.strip()))
    return p


def start(datadir, port):
    datadir = os.path.abspath(datadir)
    pgdata = os.path.join(datadir, "data")
    os.makedirs(datadir, exist_ok=True)
    if len(datadir) > 90:
        sys.exit("scratch directory path too long for a unix socket (max ~90 chars): " + datadir)
    if not os.path.exists(os.path.join(pgdata, "PG_VERSION")):
        subprocess.run([pg_bin("initdb"), "-D", pgdata, "-A", "trust", "-E", "UTF8", "--locale=C",
                        "-U", getpass.getuser()], check=True, stdout=subprocess.DEVNULL)
    st = subprocess.run([pg_bin("pg_ctl"), "-D", pgdata, "status"], capture_output=True)
    if st.returncode != 0:
        opts = "-c listen_addresses='' -c unix_socket_directories='%s' -c port=%d -c fsync=off" % (datadir, port)
        subprocess.run([pg_bin("pg_ctl"), "-D", pgdata, "-l", os.path.join(datadir, "server.log"),
                        "-o", opts, "-w", "start"], check=True, stdout=subprocess.DEVNULL)
    env = dict(os.environ, PGHOST=datadir, PGPORT=str(port), PGUSER=getpass.getuser())
    for _ in range(50):
        if psql(env, "select 1", dbname="postgres", check=False).returncode == 0:
            return env
        time.sleep(0.2)
    sys.exit("scratch server did not come up; see %s/server.log" % datadir)


def stop(datadir):
    pgdata = os.path.join(os.path.abspath(datadir), "data")
    subprocess.run([pg_bin("pg_ctl"), "-D", pgdata, "-m", "fast", "-w", "stop"], check=False,
                   stdout=subprocess.DEVNULL)


def load_fixture(env, create_db=True):
    """Load fixture/schema.sql and fixture/data.sql into env's PGDATABASE."""
    db = env.get("PGDATABASE", DEFAULT_DB)
    env = dict(env, PGDATABASE=db)
    if create_db:
        exists = psql(env, "select 1 from pg_database where datname = '%s'" % db, dbname="postgres",
                      check=False)
        if exists.returncode == 0 and exists.stdout.strip() != "1":
            psql(env, 'create database "%s"' % db, dbname="postgres")
    for f in ("schema.sql", "data.sql"):
        psql(env, file=os.path.join(HERE, "fixture", f))
    return env


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("start", "stop", "env"):
        s = sub.add_parser(name)
        s.add_argument("dir")
        s.add_argument("--port", type=int, default=DEFAULT_PORT)
    s = sub.add_parser("load")
    add_conn_args(s)
    s.add_argument("--no-create-db", action="store_true",
                   help="load into an existing database (for servers without CREATE DATABASE)")
    a = ap.parse_args()
    if a.cmd == "start":
        start(a.dir, a.port)
        print("started; connect with: psql -h %s -p %d -d postgres" % (os.path.abspath(a.dir), a.port))
    elif a.cmd == "stop":
        stop(a.dir)
    elif a.cmd == "env":
        print("export PGHOST=%s PGPORT=%d PGDATABASE=%s PGUSER=%s" % (
            os.path.abspath(a.dir), a.port, DEFAULT_DB, getpass.getuser()))
    elif a.cmd == "load":
        env = load_fixture(conn_env(a), create_db=not a.no_create_db)
        print("loaded fixture into", describe(env))


if __name__ == "__main__":
    main()
