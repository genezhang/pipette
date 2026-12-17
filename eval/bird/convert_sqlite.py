#!/usr/bin/env python3
"""Load BIRD SQLite databases into PostgreSQL, one PostgreSQL database per BIRD database.

    python3 -I bird/convert_sqlite.py --root DIR [--prefix bt_] [--only db1,db2] [--jobs 4] [conn flags]

DIR holds one directory per BIRD database, each with <db_id>.sqlite (the layout of BIRD's
train_databases/ and dev_databases/). Each lands in a PostgreSQL database named
<prefix><db_id>, schema `public`, dropped and recreated. Connection flags are the libpq ones
(see pg_scratch.py), e.g. from `eval "$(python3 bird/setup_bird.py env ROOT)"`.

The conventions follow BIRD's own PostgreSQL edition of the dev databases, so that training
and test databases look alike:
  - a name that is a plain identifier is lowercased (raceId -> raceid); any other name keeps
    its spelling and is quoted ("First Date");
  - declared INTEGER -> bigint, REAL/FLOAT/DOUBLE/NUMERIC/DECIMAL -> real, DATE -> date,
    DATETIME/TIMESTAMP -> timestamptz, anything else -> text;
  - NOT NULL is kept only on primary keys; primary and foreign keys are kept;
  - each database's time zone is UTC, so a timestamptz shows the wall-clock text SQLite holds.
    (BIRD's own edition of codebase_community was loaded in UTC+8: its timestamps read 8 hours
    earlier than SQLite's, which changes the result of 3 of Mini-Dev's 495 gold queries.)
SQLite does not enforce declared types, so every column is first loaded as text and then
given the declared type only if every value converts (pg_input_is_valid); otherwise the next
type in its chain (bigint -> real -> text). An empty string in a non-text column becomes
NULL, as SQLite tools commonly treat it; this is counted in the report. A foreign key whose
existing rows violate is skipped, as in BIRD's edition (--not-valid-fks keeps it as NOT VALID);
when the referenced columns are unique in the data but not declared so, a unique constraint is
added so the key can be created. SQLite's own unique constraints are carried over.

The SQLite files are read through Python's sqlite3 module, read-only; nothing in them is
executed. Run this script with `python3 -I`.

Writes DIR/../convert_report.json unless --report is given: per database, tables, row counts,
column type changes, empty strings turned to NULL, and the fate of each key.
"""
import argparse
import concurrent.futures
import json
import os
import re
import sqlite3
import subprocess
import sys
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pg_scratch            # noqa: E402

PLAIN = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
CHAINS = {"bigint": ["bigint", "real", "text"], "real": ["real", "text"], "date": ["date", "text"],
          "timestamptz": ["timestamptz", "text"], "text": ["text"]}


def pg_name(name):
    """BIRD's PostgreSQL edition: plain identifiers lowercased, others kept as written."""
    return name.lower() if PLAIN.match(name) else name


def qi(name):
    return '"' + name.replace('"', '""') + '"'


def declared(decl):
    d = (decl or "").upper()
    if "INT" in d or "BOOL" in d:
        return "bigint"
    if any(k in d for k in ("REAL", "FLOA", "DOUB", "NUMERIC", "DECIMAL")):
        return "real"
    if "DATETIME" in d or "TIMESTAMP" in d:
        return "timestamptz"
    if "DATE" in d:
        return "date"
    return "text"


def copy_text(v):
    """A value in COPY's text format."""
    if v is None:
        return "\\N"
    if isinstance(v, bytes):
        v = v.decode("utf-8", errors="replace")
    elif isinstance(v, float):
        v = repr(v)
    else:
        v = str(v)
    return (v.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n").replace("\r", "\\r")
            .replace("\x00", ""))


def psql(env, sql, stdin=None):
    p = subprocess.run(["psql", "-X", "-q", "-At", "-v", "ON_ERROR_STOP=1", "-c", sql], env=env,
                       capture_output=True, text=True, input=stdin)
    if p.returncode != 0:
        raise RuntimeError("%s\n  in: %s" % (p.stderr.strip(), sql[:300]))
    return p.stdout


def try_psql(env, sql):
    try:
        psql(env, sql)
        return None
    except RuntimeError as e:
        return str(e).splitlines()[0]


def sqlite_tables(con):
    out = []
    for (name,) in con.execute("select name from sqlite_master where type='table' "
                               "and name not like 'sqlite_%' order by name"):
        cols = [dict(name=r[1], decl=r[2], notnull=bool(r[3]), pk=r[5])
                for r in con.execute("pragma table_info(%s)" % qi(name))]
        fks = {}
        for r in con.execute("pragma foreign_key_list(%s)" % qi(name)):
            fks.setdefault(r[0], {"table": r[2], "from": [], "to": []})
            fks[r[0]]["from"].append(r[3])
            fks[r[0]]["to"].append(r[4])
        uniques = []
        for r in con.execute("pragma index_list(%s)" % qi(name)):
            if r[2] and r[3] != "pk":              # unique, and not the primary key itself
                ic = [x[2] for x in con.execute("pragma index_info(%s)" % qi(r[1]))]
                if ic and all(ic):
                    uniques.append(ic)
        out.append(dict(name=name, cols=cols, fks=list(fks.values()), uniques=uniques))
    return out


def load_table(con, env, t, report):
    tname = pg_name(t["name"])
    cols = t["cols"]
    staging = qi("_load_" + tname)
    psql(env, "create unlogged table %s (%s)" % (staging, ", ".join(qi(pg_name(c["name"])) + " text"
                                                                    for c in cols)))
    src = ", ".join(qi(c["name"]) for c in cols)
    p = subprocess.Popen(["psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-c",
                          "copy %s from stdin" % staging], env=env, stdin=subprocess.PIPE,
                         stderr=subprocess.PIPE, text=True)
    n = 0
    try:
        for row in con.execute("select %s from %s" % (src, qi(t["name"]))):
            p.stdin.write("\t".join(copy_text(v) for v in row) + "\n")
            n += 1
        p.stdin.close()
    except BrokenPipeError:
        pass
    err = p.stderr.read()
    if p.wait() != 0:
        raise RuntimeError("copy into %s failed: %s" % (tname, err.strip()))

    # the type each column can take, and how many empty strings it holds
    checks = []
    for c in cols:
        col = qi(pg_name(c["name"]))
        for ty in CHAINS[declared(c["decl"])][:-1]:
            checks.append("bool_and(%s is null or %s = '' or pg_input_is_valid(%s, '%s'))"
                          % (col, col, col, ty))
        checks.append("count(*) filter (where %s = '')" % col)
    vals = psql(env, "select %s from %s" % (", ".join(checks), staging)).strip().split("|") if checks else []
    exprs, i, info = [], 0, report.setdefault("tables", {}).setdefault(tname, {"rows": n})
    for c in cols:
        col = qi(pg_name(c["name"]))
        want = declared(c["decl"])
        chain = CHAINS[want]
        got = chain[-1]
        for ty in chain[:-1]:
            ok = vals[i] in ("t", "")          # "" = no rows
            i += 1
            if ok and got == chain[-1]:
                got = ty
        empties = int(vals[i] or 0)
        i += 1
        if got != want:
            info.setdefault("type_changed", {})[pg_name(c["name"])] = "%s -> %s" % (want, got)
        if got == "text":
            exprs.append(col)
        else:
            if empties:
                info.setdefault("empty_to_null", {})[pg_name(c["name"])] = empties
            exprs.append("nullif(%s, '')::%s" % (col, got))
        c["pg_type"] = got
    defs = ", ".join("%s %s" % (qi(pg_name(c["name"])), c["pg_type"]) for c in cols)
    psql(env, "create table %s (%s); insert into %s select %s from %s; drop table %s"
         % (qi(tname), defs, qi(tname), ", ".join(exprs), staging, staging))
    return tname


def convert_db(root, db, env_base, prefix, report_all, lock, not_valid_fks=False):
    path = os.path.join(root, db, db + ".sqlite")
    pgdb = prefix + db.lower()
    admin = dict(env_base, PGDATABASE="postgres")
    psql(admin, "drop database if exists %s" % qi(pgdb))
    psql(admin, "create database %s" % qi(pgdb))
    # SQLite's DATETIME values carry no zone. Loading and reading them in UTC keeps the wall-clock
    # text SQLite holds, whatever the server's own time zone is.
    psql(admin, "alter database %s set timezone to 'UTC'" % qi(pgdb))
    env = dict(env_base, PGDATABASE=pgdb)
    rep = {"pg_database": pgdb, "keys": []}
    con = sqlite3.connect("file:%s?mode=ro" % path, uri=True)
    con.text_factory = lambda b: b.decode("utf-8", errors="replace")
    tables = sqlite_tables(con)
    for t in tables:
        load_table(con, env, t, rep)
    con.close()
    names = {t["name"].lower(): t for t in tables}
    for t in tables:                                   # primary keys
        pk = [c for c in sorted(t["cols"], key=lambda c: c["pk"]) if c["pk"]]
        if not pk:
            continue
        cols = ", ".join(qi(pg_name(c["name"])) for c in pk)
        err = try_psql(env, "alter table %s add primary key (%s)" % (qi(pg_name(t["name"])), cols))
        if err:   # duplicates or nulls in the declared key: keep a plain index, record it
            rep["keys"].append({"table": pg_name(t["name"]), "kind": "primary", "result": "skipped", "why": err})
    for t in tables:                                   # unique constraints declared in SQLite
        for u in t["uniques"]:
            err = try_psql(env, "alter table %s add unique (%s)" % (
                qi(pg_name(t["name"])), ", ".join(qi(pg_name(c)) for c in u)))
            if err:
                rep["keys"].append({"table": pg_name(t["name"]), "kind": "unique", "columns": u,
                                    "result": "skipped", "why": err})
    for t in tables:                                   # foreign keys
        for fk in t["fks"]:
            ref = names.get((fk["table"] or "").lower())
            if not ref:
                rep["keys"].append({"table": pg_name(t["name"]), "kind": "foreign", "result": "skipped",
                                    "why": "referenced table %s does not exist" % fk["table"]})
                continue
            to = fk["to"]
            if any(x is None for x in to):              # REFERENCES t with no columns: t's primary key
                to = [c["name"] for c in sorted(ref["cols"], key=lambda c: c["pk"]) if c["pk"]]
            # SQLite matches column names case-insensitively
            refcols = {c["name"].lower(): c["name"] for c in ref["cols"]}
            owncols = {c["name"].lower(): c["name"] for c in t["cols"]}
            try:
                src = [owncols[x.lower()] for x in fk["from"]]
                dst = [refcols[x.lower()] for x in to]
            except (KeyError, AttributeError):
                rep["keys"].append({"table": pg_name(t["name"]), "kind": "foreign", "result": "skipped",
                                    "why": "unknown column in %s -> %s(%s)" % (fk["from"], fk["table"], to)})
                continue
            sql = "alter table %s add foreign key (%s) references %s (%s)" % (
                qi(pg_name(t["name"])), ", ".join(qi(pg_name(x)) for x in src),
                qi(pg_name(ref["name"])), ", ".join(qi(pg_name(x)) for x in dst))
            item = {"table": pg_name(t["name"]), "kind": "foreign",
                    "columns": [pg_name(x) for x in src], "references": pg_name(ref["name"])}
            err = try_psql(env, sql)
            if err and "no unique constraint" in err:
                # the referenced columns are unique in the data but not declared so: declare it
                if try_psql(env, "alter table %s add unique (%s)" % (
                        qi(pg_name(ref["name"])), ", ".join(qi(pg_name(x)) for x in dst))) is None:
                    item["added_unique_on_reference"] = True
                    err = try_psql(env, sql)
            if err is None:
                item["result"] = "valid"
            elif not_valid_fks is False:
                item["result"], item["why"] = "skipped", err
            else:
                err2 = try_psql(env, sql + " not valid")
                item["result"] = "not_valid" if err2 is None else "skipped"
                item["why"] = err if err2 is None else err2
            rep["keys"].append(item)
    # As setup_bird.py does for BIRD's edition: index every foreign-key column, as a real database
    # would, so that a lookup through a relationship does not scan the child table per parent row.
    ddl = psql(env, """
        SELECT format('CREATE INDEX IF NOT EXISTS %I ON %I.%I (%s)',
                      left('fkidx_' || r.relname || '_' || c.conname, 60), n.nspname, r.relname,
                      (SELECT string_agg(quote_ident(a.attname), ', ' ORDER BY k.ord)
                       FROM unnest(c.conkey) WITH ORDINALITY k(attnum, ord)
                       JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum))
        FROM pg_constraint c
        JOIN pg_class r ON r.oid = c.conrelid
        JOIN pg_namespace n ON n.oid = r.relnamespace
        WHERE c.contype = 'f' AND n.nspname = 'public'""")
    for stmt in ddl.splitlines():
        if stmt.strip():
            psql(env, stmt)
    psql(env, "analyze")
    with lock:
        report_all[db] = rep
    return db


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", required=True)
    ap.add_argument("--prefix", default="bt_")
    ap.add_argument("--only", help="comma-separated BIRD db_ids")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--report")
    ap.add_argument("--not-valid-fks", action="store_true",
                    help="keep a foreign key that existing rows violate, as NOT VALID (default: skip it, "
                         "as BIRD's PostgreSQL edition of the dev databases does)")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    env = pg_scratch.conn_env(a)
    dbs = sorted(d for d in os.listdir(a.root) if os.path.isfile(os.path.join(a.root, d, d + ".sqlite")))
    if a.only:
        want = set(a.only.split(","))
        dbs = [d for d in dbs if d in want]
    report, lock = {}, threading.Lock()
    with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:
        futs = {pool.submit(convert_db, a.root, d, env, a.prefix, report, lock, a.not_valid_fks): d for d in dbs}
        for f in concurrent.futures.as_completed(futs):
            try:
                print("done", f.result(), file=sys.stderr)
            except Exception as e:                      # keep going; the report lists the failure
                report[futs[f]] = {"error": str(e)[:2000]}
                print("FAILED", futs[f], str(e)[:300], file=sys.stderr)
    out = a.report or os.path.join(os.path.dirname(os.path.abspath(a.root)), "convert_report.json")
    with open(out, "w") as f:
        json.dump(dict(sorted(report.items())), f, indent=1)
    print("report:", out, file=sys.stderr)


if __name__ == "__main__":
    main()
