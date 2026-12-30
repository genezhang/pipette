#!/usr/bin/env python3
"""BIRD training databases with some columns moved into jsonb, for training on JSON-heavy schemas.

    eval "$(python3 bird/setup_bird.py env ROOT)"
    PIPETTE_BIN=/path/to/pipette python3 -I train/json_repack.py \\
        --questions bird/train/questions.jsonl --out bird/train_json [--dbs movies_4,hockey] [--seed 1]

BIRD has no JSON, so a model trained on it has never read a json column. This copies BIRD training
databases (<dbname> -> <dbname>_j, CREATE DATABASE ... TEMPLATE, the original untouched) and, in a
few tables of each, moves groups of non-key columns into 1-3 jsonb columns with 1-2 levels of
nesting. The data is the same, so the gold rows of the training questions still hold: nothing is
relabelled. What the repack does, deterministically from --seed and the database name:

  - Never moves a primary-key, unique, foreign-key (either side) or indexed column, a column a gold
    query joins on (`a.x = b.y`, USING), a column named like a key (`...id`), or a column named like
    another table's primary key. Joins stay plain.
  - Prefers tables and columns the gold queries name, and moves some unnamed columns too.
  - JSON keys are the column names (non-identifier names made snake_case); columns sharing a prefix
    may become a nested object (`movie_title`, `movie_url` -> `movie.title`, `movie.url`), and in a
    json column of several kinds the less common kinds may go under `stats`, `dates` or `info`.
    A null value is a missing key (jsonb_strip_nulls).
  - A number column is stored as JSON numbers, as strings, or mixed (strings for some values), chosen
    per column. Text, dates and timestamps are strings, as PostgreSQL prints them.

Checks, before anything is written:
  - every repacked table, rebuilt from its json paths with casts, equals the original table (a
    multiset hash of the rows, compared across the two databases);
  - every question, as the read-only role on the new database: its gold query (BIRD's SQLite SQL
    with backticks, double-quoted strings and `LIMIT a, b` adapted; SQLite's strftime, julianday,
    iif, instr and substr defined for the check as pg_temp functions), with each repacked table
    replaced by that rebuild, `(SELECT ..., CAST(j #>> '{k1,k2}' AS real) AS col ... FROM t)`, must
    give the gold rows; and so must the same query with every LIMIT keeping its ties (FETCH FIRST n
    ROWS WITH TIES, or no LIMIT where there is no ORDER BY), since otherwise the answer depends on
    which tied row the server returns first. A question is dropped, with its reason in
    dropped.jsonl, when the check fails or times out (`gold_not_pg` if the gold fails on the source
    database too: SQLite's dialect; `rewrite_*` when only the rewrite fails, most often a column a
    GROUP BY of the key implies, which PostgreSQL stops allowing once the table is a subquery), when
    the LIMIT cuts through ties (`limit_ties`), when it reads `*` of a repacked table (`star`), or
    when it names a key the catalog's sample does not hold (`key_unsampled`). A column the sample
    would likely miss (under 10 non-null values in 2000 rows, by pg_stats) is never moved.

The schema file of each new database is the original's (descriptions, values), with the moved
columns replaced by the json columns, their structure added by `pipette catalog --conn ... --merge`,
and each json column's description listing its keys: path, the JSON types the sample saw, whether
the key may be absent, and the original column's description. `pipette describe` shows a column
and its description, not the key paths, so the description is where a prompt gets them.

Written under --out (derived from BIRD, CC BY-SA 4.0; gitignored, never committed):
  schemas/<db_id>.json   questions.jsonl   dropped.jsonl   report.json
questions.jsonl has the input's fields (id + "_j", `schema` and `dbname` of the new database, gold
rows unchanged), plus `json_paths` (the moved columns the gold query names, as Pipette paths
`table.column.key`) and, when it needed no pg_temp function, `gold_sql_j` (the checked PostgreSQL
query on the new database, for a replay run).

A new database made by an earlier run from the same plan is reused (its COMMENT holds the plan's
hash); one from another plan is rebuilt with --recreate; --rebuild rebuilds all. `--drop` removes
the copies (only databases this script made). A source database must have no open connection when
it is copied: pg_stat_activity is polled for up to 60 s, then the database is skipped. Databases
over --max-db-mb are skipped, to keep the copies small. Everything but building runs as the
read-only --db-user (default pipette_reader): the checks, the catalog, reading the sources.
"""
import argparse
import concurrent.futures
import csv
import getpass
import hashlib
import io
import json
import os
import random
import re
import subprocess
import sys
import time
from collections import Counter, OrderedDict

HERE = os.path.dirname(os.path.abspath(__file__))
HARNESS = os.path.dirname(HERE)
sys.path.insert(0, HARNESS)
sys.path.insert(0, os.path.join(HARNESS, "executors"))
import pg_scratch            # noqa: E402
import scoring               # noqa: E402
import sql_psql              # noqa: E402

PLAIN = re.compile(r"^[a-z_][a-z0-9_]*$")
NUM_TYPES = {"bigint", "integer", "smallint", "real", "double precision", "numeric"}
DATE_TYPES = {"date", "timestamptz", "timestamp with time zone", "timestamp", "timestamp without time zone"}
KEYWORDS = set("""select from where join inner left right full cross outer natural on using group order by
limit offset having union except intersect all distinct as and or not in is null like between case when
then else end exists window set values with asc desc""".split())
STOP_FROM = {"where", "group", "order", "limit", "having", "union", "except", "intersect", "on", "using",
             "window", "select", "offset"}
NUM_NAMES = ["stats", "metrics", "figures", "measures"]
TEXT_NAMES = ["info", "details", "attributes", "profile"]
DATE_NAMES = ["dates", "timeline"]
MIXED_NAMES = ["details", "data", "attributes", "extra"]
LEAF_DESC_CHARS = 160


def qi(name):
    return '"' + name.replace('"', '""') + '"'


def ql(s):
    return "'" + s.replace("'", "''") + "'"


# ---------------------------------------------------------------- SQL tokens

TOKEN = re.compile(r"""
 (?P<ws>\s+|--[^\n]*|/\*.*?\*/)
|(?P<str>'(?:[^']|'')*')
|(?P<dq>"(?:[^"]|"")*")
|(?P<bq>`[^`]*`)
|(?P<br>\[[^\]]*\])
|(?P<num>\d+(?:\.\d*)?(?:[eE][-+]?\d+)?|\.\d+(?:[eE][-+]?\d+)?)
|(?P<word>[A-Za-z_][A-Za-z_0-9$]*)
|(?P<op>.)""", re.S | re.X)


def tokens(sql):
    return [[m.lastgroup, m.group()] for m in TOKEN.finditer(sql)]


def ident(tok):
    """The name a token names (None for a non-identifier), and whether it was quoted."""
    k, s = tok
    if k == "word":
        return s, False
    if k == "dq":
        return s[1:-1].replace('""', '"'), True
    if k in ("bq", "br"):
        return s[1:-1], True
    return None, False


def adapt(sql, known):
    """BIRD's SQLite gold as PostgreSQL reads it: quoted names resolved against the database's names
    (`known`: lower-case name -> PostgreSQL name), a double-quoted word that names nothing becomes a
    string (SQLite's own fallback), and LIMIT a, b becomes LIMIT b OFFSET a. Returns a token list."""
    toks = tokens(sql)
    for t in toks:
        if t[0] in ("dq", "bq", "br"):
            name, _ = ident(t)
            pg = known.get(name.lower())
            if pg is not None:
                t[:] = ["dq", qi(pg)]
            elif t[0] == "dq":
                t[:] = ["str", ql(name)]
            else:
                t[:] = ["dq", qi(name)]
    sig = [i for i, t in enumerate(toks) if t[0] != "ws"]
    for n in range(len(sig) - 3):
        a, b, c, d = (toks[sig[n + j]] for j in range(4))
        if a[0] == "word" and a[1].lower() == "limit" and b[0] == "num" and c[1] == "," and d[0] == "num":
            b[1], c[1], d[1] = d[1], " OFFSET", " " + b[1]
            c[0] = "word"
    return toks


def ties_variant(toks):
    """The query with each LIMIT made to keep ties (FETCH FIRST n ROWS WITH TIES), or removed where
    its SELECT has no ORDER BY; None if it has no LIMIT. If the variant answers differently, the
    answer depends on which of the tied rows the server returns first. Same length as the input."""
    sig = [i for i, t in enumerate(toks) if t[0] != "ws"]
    out = [list(t) for t in toks]
    low = [toks[i][1].lower() if toks[i][0] == "word" else toks[i][1] for i in sig]
    depth, ordered, changed = 0, {0: False}, False
    for n, w in enumerate(low):
        if w == "(":
            depth += 1
            ordered[depth] = False
        elif w == ")":
            depth = max(0, depth - 1)
        elif w == "select":
            ordered[depth] = False
        elif w == "order" and n + 1 < len(low) and low[n + 1] == "by":
            ordered[depth] = True
        elif w == "limit" and n + 1 < len(low) and toks[sig[n + 1]][0] == "num":
            num = toks[sig[n + 1]][1]
            off = None
            if n + 3 < len(low) and low[n + 2] == "offset" and toks[sig[n + 3]][0] == "num":
                off = toks[sig[n + 3]][1]
                out[sig[n + 2]] = ["ws", ""]
                out[sig[n + 3]] = ["ws", ""]
            if ordered.get(depth):
                out[sig[n]] = ["word", ("OFFSET %s ROWS " % off if off else "") + "FETCH FIRST"]
                out[sig[n + 1]] = ["word", "%s ROWS WITH TIES" % num]
            else:
                out[sig[n]] = ["ws", ""]
                out[sig[n + 1]] = ["ws", ""]
            changed = True
    return out if changed else None


def render(toks):
    return "".join(t[1] for t in toks)


def analyse(toks, tables):
    """Which tables a query reads, where (token indexes of table positions, with whether an alias
    follows), the (table, column) pairs it names (an over-approximation: an unqualified name counts
    for every table read that has it), the columns it joins on, and the tables read with `*`.
    `tables`: lower-case table name -> {"name": pg name, "cols": {lower: pg name}}."""
    sig = [i for i, t in enumerate(toks) if t[0] != "ws"]
    words = [toks[i] for i in sig]
    low = [w[1].lower() if w[0] == "word" else None for w in words]
    ctx = [False]
    positions = []          # (sig index, table lower, has_alias)
    expect = False
    for n, w in enumerate(words):
        if w[1] == "(":
            ctx.append(False)
            expect = False
            continue
        if w[1] == ")":
            if len(ctx) > 1:
                ctx.pop()
            expect = False
            continue
        if expect:
            expect = False
            name, _ = ident(w)
            if name is not None and name.lower() in tables:
                nxt = words[n + 1] if n + 1 < len(words) else None
                has_alias = False
                if nxt is not None:
                    nn, _ = ident(nxt)
                    if nxt[0] == "word" and nxt[1].lower() == "as":
                        has_alias = True
                    elif nn is not None and not (nxt[0] == "word" and nxt[1].lower() in KEYWORDS):
                        has_alias = True
                positions.append((n, name.lower(), has_alias))
            continue
        if low[n] in ("from", "join"):
            ctx[-1] = True
            expect = True
        elif low[n] in STOP_FROM:
            ctx[-1] = False
        elif w[1] == "," and ctx[-1]:
            expect = True
    read = {p[1] for p in positions}
    alias = {t: t for t in read}
    for n, t, has_alias in positions:
        if has_alias:
            j = n + 1
            if words[j][0] == "word" and words[j][1].lower() == "as":
                j += 1
            if j < len(words):
                a, _ = ident(words[j])
                if a:
                    alias[a.lower()] = t
    uses, joins, star = set(), set(), set()

    def resolve(n):
        """(table or None, column lower) for an identifier at sig index n, or None."""
        name, _ = ident(words[n])
        if name is None:
            return None
        if n >= 2 and words[n - 1][1] == "." and ident(words[n - 2])[0]:
            q = ident(words[n - 2])[0].lower()
            return alias.get(q), name.lower()
        return None, name.lower()

    for n, w in enumerate(words):
        if w[1] == "*":
            prev = words[n - 1] if n else None
            if prev is not None and prev[1] == "." and n >= 2:
                t = alias.get((ident(words[n - 2])[0] or "").lower())
                star.update([t] if t else read)
            elif prev is None or (prev[0] == "word" and prev[1].lower() in ("select", "distinct")) or prev[1] == ",":
                star.update(read)
            continue
        r = resolve(n)
        if r is None or (n + 1 < len(words) and words[n + 1][1] == "."):
            continue
        t, c = r
        for tt in ([t] if t else read):
            if tt in tables and c in tables[tt]["cols"]:
                uses.add((tt, c))
        # a.x = b.y: both sides are join columns
        if (n >= 2 and words[n - 1][1] == "." and n + 4 < len(words) and words[n + 1][1] == "="
                and words[n + 3][1] == "." and ident(words[n + 2])[0] and resolve(n + 4) is not None):
            joins.add(r)
            joins.add(resolve(n + 4))
        if low[n] == "using" and n + 1 < len(words) and words[n + 1][1] == "(":
            j = n + 2
            while j < len(words) and words[j][1] != ")":
                nm, _ = ident(words[j])
                if nm:
                    joins.add((None, nm.lower()))
                j += 1
    return {"positions": positions, "read": read, "uses": uses, "joins": joins, "star": star, "sig": sig}


def rewrite(toks, info, rebuild):
    """The query with each repacked table read replaced by its rebuild from the json paths."""
    out = [list(t) for t in toks]
    for n, t, has_alias in info["positions"]:
        if t not in rebuild:
            continue
        i = info["sig"][n]
        sub = "(%s)" % rebuild[t]["sql"]
        out[i] = ["op", sub if has_alias else "%s AS %s" % (sub, qi(rebuild[t]["name"]))]
    return render(out)


# ---------------------------------------------------------------- database helpers

def env_for(base, dbname):
    return dict(base, PGDATABASE=dbname)


def q1(env, sql):
    return pg_scratch.psql(env, sql).stdout.strip()


def conninfo(env):
    parts = {"host": env.get("PGHOST", "127.0.0.1"), "port": env.get("PGPORT", "5432"),
             "dbname": env["PGDATABASE"], "user": env.get("PGUSER") or getpass.getuser()}
    return " ".join("%s='%s'" % (k, v.replace("\\", "\\\\").replace("'", "\\'")) for k, v in parts.items())


def indexed_columns(env):
    rows = q1(env, """
        SELECT c.relname || E'\\t' || a.attname
        FROM pg_index i JOIN pg_class c ON c.oid = i.indrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = ANY (i.indkey)
        WHERE n.nspname = 'public'""")
    out = set()
    for line in rows.splitlines():
        if "\t" in line:
            t, c = line.split("\t", 1)
            out.add((t.lower(), c.lower()))
    return out


# SQLite functions BIRD's gold queries use that PostgreSQL lacks (or, for substr, reads differently:
# a negative start counts from the end), defined for the check only, in pg_temp, which is searched
# for functions only when named: compat() qualifies the calls.
COMPAT_FUNCS = ("strftime", "iif", "instr", "substr", "julianday")
COMPAT_SQL = r"""
CREATE FUNCTION pg_temp.strftime(f text, v text) RETURNS text LANGUAGE plpgsql AS $$
DECLARE t timestamp;
BEGIN
  IF v IS NULL OR f IS NULL THEN RETURN NULL; END IF;
  IF lower(v) = 'now' THEN t := localtimestamp;
  ELSE BEGIN t := v::timestamp; EXCEPTION WHEN others THEN RETURN NULL; END;
  END IF;
  RETURN replace(replace(replace(replace(replace(replace(replace(replace(replace(f,
    '%Y', to_char(t, 'YYYY')), '%m', to_char(t, 'MM')), '%d', to_char(t, 'DD')), '%H', to_char(t, 'HH24')),
    '%M', to_char(t, 'MI')), '%S', to_char(t, 'SS')), '%j', to_char(t, 'DDD')),
    '%w', extract(dow FROM t)::int::text), '%s', extract(epoch FROM t)::bigint::text);
END $$;
CREATE FUNCTION pg_temp.strftime(f text, v date) RETURNS text LANGUAGE sql AS $$ SELECT pg_temp.strftime(f, v::text) $$;
CREATE FUNCTION pg_temp.strftime(f text, v timestamptz) RETURNS text LANGUAGE sql
  AS $$ SELECT pg_temp.strftime(f, v::timestamp::text) $$;
CREATE FUNCTION pg_temp.julianday(v text) RETURNS double precision LANGUAGE plpgsql AS $$
DECLARE t timestamp;
BEGIN
  IF v IS NULL THEN RETURN NULL; END IF;
  IF lower(v) = 'now' THEN t := localtimestamp;
  ELSE BEGIN t := v::timestamp; EXCEPTION WHEN others THEN RETURN NULL; END;
  END IF;
  RETURN extract(epoch FROM t) / 86400.0 + 2440587.5;
END $$;
CREATE FUNCTION pg_temp.julianday(v date) RETURNS double precision LANGUAGE sql AS $$ SELECT pg_temp.julianday(v::text) $$;
CREATE FUNCTION pg_temp.julianday(v timestamptz) RETURNS double precision LANGUAGE sql
  AS $$ SELECT pg_temp.julianday(v::timestamp::text) $$;
CREATE FUNCTION pg_temp.iif(c boolean, a anycompatible, b anycompatible) RETURNS anycompatible LANGUAGE sql
  AS $$ SELECT CASE WHEN c THEN a ELSE b END $$;
CREATE FUNCTION pg_temp.instr(a anyelement, b text) RETURNS integer LANGUAGE sql AS $$ SELECT strpos(a::text, b) $$;
CREATE FUNCTION pg_temp.substr(v anyelement, s bigint, n bigint) RETURNS text LANGUAGE sql AS $$
  SELECT CASE WHEN s < 0 THEN pg_catalog.substr(v::text, greatest(length(v::text) + s + 1, 1)::int, n::int)
              WHEN s = 0 THEN pg_catalog.substr(v::text, 1, greatest(n - 1, 0)::int)
              ELSE pg_catalog.substr(v::text, s::int, n::int) END $$;
CREATE FUNCTION pg_temp.substr(v anyelement, s bigint) RETURNS text LANGUAGE sql AS $$
  SELECT CASE WHEN s < 0 THEN pg_catalog.substr(v::text, greatest(length(v::text) + s + 1, 1)::int)
              ELSE pg_catalog.substr(v::text, greatest(s, 1)::int) END $$;
"""


def compat(toks):
    """The token list with calls of COMPAT_FUNCS qualified (pg_temp.strftime), and whether any was.
    Same length as the input, so analyse()'s token positions still hold."""
    sig = [i for i, t in enumerate(toks) if t[0] != "ws"]
    out = [list(t) for t in toks]
    used = False
    for n, i in enumerate(sig[:-1]):
        t = toks[i]
        if (t[0] == "word" and t[1].lower() in COMPAT_FUNCS and toks[sig[n + 1]][1] == "("
                and (n == 0 or toks[sig[n - 1]][1] != ".")):
            out[i] = ["word", "pg_temp." + t[1].lower()]
            used = True
            # strftime('%J', x) is a number in SQLite's arithmetic: julianday(x)
            if (t[1].lower() == "strftime" and n + 3 < len(sig) and toks[sig[n + 2]][1] == "'%J'"
                    and toks[sig[n + 3]][1] == ","):
                out[i] = ["word", "pg_temp.julianday"]
                out[sig[n + 2]] = ["ws", ""]
                out[sig[n + 3]] = ["ws", ""]
    return out, used


def sparse_columns(env, schema, min_values=10):
    """(table, column) pairs, lower-case, that a sample of 2000 rows (what `pipette catalog` reads of a
    json column) would likely hold fewer than min_values non-null values of, all-null ones included:
    moved into json, such a key could be missing from the catalog. From pg_stats where it has the
    column, else counted."""
    stats = {}
    for line in q1(env, "SELECT tablename || E'\\t' || attname || E'\\t' || null_frac FROM pg_stats "
                        "WHERE schemaname = 'public'").splitlines():
        parts = line.split("\t")
        if len(parts) == 3:
            stats[(parts[0].lower(), parts[1].lower())] = float(parts[2])
    out = set()
    for t in schema["tables"]:
        n = min(int(t.get("rows") or 0), 2000)
        tl = t["name"].lower()
        missing = [c for c in t["columns"] if (tl, c["name"].lower()) not in stats]
        if missing:
            counts = q1(env, "SELECT %s FROM %s" % (", ".join("count(%s)::text" % qi(c["name"]) for c in missing),
                                                     qi(t["name"]))).split("|")
            for c, k in zip(missing, counts):
                stats[(tl, c["name"].lower())] = 1 - int(k) / max(1, int(t.get("rows") or 0))
        for c in t["columns"]:
            if (1 - stats[(tl, c["name"].lower())]) * n < min_values:
                out.add((tl, c["name"].lower()))
    return out


def run_sql(env, sql, timeout_ms):
    """One SELECT, as executors/sql_psql.py runs it (read-only, rolled back, same output), with the
    compat functions defined first. Run as the read-only role (--db-user): the transaction is read-write
    only while it creates the session's temporary functions, which the ROLLBACK removes."""
    stmts, backslash = sql_psql.scan(sql)
    if len(stmts) != 1 or backslash:
        return {"status": "error", "diagnostic": "not exactly one statement"}
    script = ("SET statement_timeout = %d;\nBEGIN READ WRITE;\n%s\nSET LOCAL transaction_read_only = on;\n%s\n;\nROLLBACK;\n"
              % (timeout_ms, COMPAT_SQL, stmts[0].strip()))
    cmd = ["psql", "-X", "-q", "--csv", "-v", "ON_ERROR_STOP=1", "-P", "null=" + sql_psql.NULL, "-f", "-"]
    try:
        p = subprocess.run(cmd, input=script, env=env, capture_output=True, text=True, timeout=timeout_ms / 1000 + 30)
    except subprocess.TimeoutExpired:
        return {"status": "error", "diagnostic": "ERROR: psql timed out"}
    if p.returncode != 0:
        return {"status": "error", "diagnostic": re.sub(r"^psql:<stdin>:\d+: ", "", p.stderr.strip(), flags=re.M)}
    rd = list(csv.reader(io.StringIO(p.stdout)))
    if not rd:
        return {"status": "error", "diagnostic": "no result set"}
    rows = [[None if v == sql_psql.NULL else v for v in (r or [""])] for r in rd[1:]]
    if len(rows) > sql_psql.MAX_ROWS:
        return {"status": "error", "diagnostic": "more than %d rows" % sql_psql.MAX_ROWS}
    return {"status": "ok", "columns": rd[0], "rows": rows}


def is_timeout(why):
    return "statement timeout" in why or "psql timed out" in why


def matches(q, res):
    if res["status"] != "ok":
        return False, res["diagnostic"].splitlines()[0][:200] if res.get("diagnostic") else "error"
    return scoring.compare(q["gold_rows"], res["rows"], q.get("ordered", False),
                           as_set=q.get("compare") == "set", float_tolerance=q.get("float_tolerance"))


# ---------------------------------------------------------------- planning

def kind(ty):
    if ty in NUM_TYPES:
        return "num"
    if ty in DATE_TYPES:
        return "date"
    return "text"


def json_key(name):
    if PLAIN.match(name):
        return name
    k = re.sub(r"[^0-9A-Za-z]+", "_", name).strip("_").lower() or "field"
    return "f_" + k if k[0].isdigit() else k


def plan_database(schema, uses, joins, indexed, sparse, seed, max_tables, max_leaves):
    """Which columns of which tables go where. Deterministic in (seed, db_id, schema, uses)."""
    rng = random.Random("%s:%s" % (seed, schema["db_id"]))
    tables = schema["tables"]
    pk_names = {c.lower() for t in tables for c in t.get("primary_key", [])}
    referenced = set()
    for t in tables:
        for f in t.get("foreign_keys", []):
            for c in f["references"]["columns"]:
                referenced.add((f["references"]["table"].lower(), c.lower()))
    join_names = {c for t, c in joins if t is None}
    candidates = {}
    for t in tables:
        tl = t["name"].lower()
        fixed = {c.lower() for c in t.get("primary_key", [])}
        fixed |= {c.lower() for u in t.get("unique", []) for c in u}
        fixed |= {c.lower() for f in t.get("foreign_keys", []) for c in f["columns"]}
        own_pk = {c.lower() for c in t.get("primary_key", [])}
        cand = []
        for c in t["columns"]:
            cl = c["name"].lower()
            if (cl in fixed or (tl, cl) in referenced or (tl, cl) in indexed or (tl, cl) in joins or (tl, cl) in sparse
                    or cl in join_names or re.search(r"id$", cl) or (cl in pk_names and cl not in own_pk)):
                continue
            cand.append(c)
        if len(cand) >= 2:
            candidates[tl] = cand
    score = {tl: sum(uses.get((tl, c["name"].lower()), 0) for c in cand) for tl, cand in candidates.items()}
    used_tables = sorted((tl for tl in candidates if score[tl] > 0), key=lambda tl: (-score[tl], tl))
    if not candidates:
        return []
    n_tables = rng.randint(1, max(1, min(max_tables, len(used_tables) or 1)))
    chosen = used_tables[:n_tables] or [rng.choice(sorted(candidates))]
    by_lower = {t["name"].lower(): t for t in tables}
    plan = []
    for tl in chosen:
        t = by_lower[tl]
        cand = candidates[tl]
        leaves = [c for c in cand if rng.random() < (0.85 if uses.get((tl, c["name"].lower())) else 0.5)]
        if len(leaves) < 2:
            rest = sorted((c for c in cand if c not in leaves), key=lambda c: -uses.get((tl, c["name"].lower()), 0))
            leaves += rest[:2 - len(leaves)]
        if len(leaves) > max_leaves:          # the most named first, then at random
            order = sorted(leaves, key=lambda c: (-uses.get((tl, c["name"].lower()), 0), rng.random()))
            leaves = order[:max_leaves]
        leaves = [c for c in t["columns"] if c in leaves]          # table order
        plan.append(shape_table(t, leaves, rng))
    return plan


def shape_table(t, leaves, rng):
    taken = {c["name"].lower() for c in t["columns"]}
    buckets = [[c for c in leaves if kind(c["type"]) == k] for k in ("num", "text", "date")]
    buckets = [b for b in buckets if b]
    k = rng.randint(1, max(1, min(3, len(leaves) // 2)))
    while len(buckets) > k:
        buckets.sort(key=len)
        buckets = [buckets[0] + buckets[1]] + buckets[2:]
    while len(buckets) < k and max(len(b) for b in buckets) >= 2:
        buckets.sort(key=len)
        big = buckets.pop()
        rng.shuffle(big)
        half = len(big) // 2
        buckets += [big[:half], big[half:]]
    jsons = []
    for b in buckets:
        b = [c for c in t["columns"] if c in b]
        kinds = {kind(c["type"]) for c in b}
        names = (NUM_NAMES if kinds == {"num"} else TEXT_NAMES if kinds == {"text"}
                 else DATE_NAMES if kinds == {"date"} else MIXED_NAMES) if len(buckets) > 1 else MIXED_NAMES
        options = [n for n in names if n not in taken] or [n + "_json" for n in names if n + "_json" not in taken]
        name = rng.choice(options)
        taken.add(name)
        keys = {c["name"]: json_key(c["name"]) for c in b}
        if len(set(keys.values())) < len(keys):          # two names made the same key: keep them flat and distinct
            keys = {c["name"]: "%s_%d" % (json_key(c["name"]), i) for i, c in enumerate(b)}
        paths = {c["name"]: [keys[c["name"]]] for c in b}
        flat = set(keys.values())
        prefixes = Counter(v.split("_", 1)[0] for v in keys.values() if "_" in v.strip("_"))
        for p, n in sorted(prefixes.items()):
            members = [c for c in b if keys[c["name"]].split("_", 1)[0] == p and "_" in keys[c["name"]].strip("_")
                       and len(paths[c["name"]]) == 1]
            rests = [keys[c["name"]].split("_", 1)[1] for c in members]
            if (2 <= len(members) < len(b) and p not in flat and all(r and not r[0].isdigit() for r in rests) and len(set(rests)) == len(rests)
                    and rng.random() < 0.75):
                for c, r in zip(members, rests):
                    paths[c["name"]] = [p, r]
                flat.add(p)
        # A bucket of several kinds: the kinds other than the most common one may go into an object
        # each (numbers under "stats", dates under "dates", text under "info").
        loose = [c for c in b if len(paths[c["name"]]) == 1]
        by_kind = Counter(kind(c["type"]) for c in loose)
        if len(by_kind) > 1 and rng.random() < 0.6:
            major = max(sorted(by_kind), key=lambda k_: by_kind[k_])
            for k_ in sorted(by_kind):
                sub = {"num": "stats", "date": "dates", "text": "info"}[k_]
                if k_ == major or sub in flat:
                    continue
                for c in loose:
                    if kind(c["type"]) == k_:
                        paths[c["name"]] = [sub, paths[c["name"]][0]]
                flat.add(sub)
        out = []
        for c in b:
            enc = "string"
            if kind(c["type"]) == "num":
                r = rng.random()
                enc = "number" if r < 0.65 else "string" if r < 0.85 else "mixed"
            out.append(OrderedDict(column=c["name"], type=c["type"], path=paths[c["name"]], enc=enc))
        jsons.append(OrderedDict(name=name, leaves=out))
    return OrderedDict(table=t["name"], jsons=jsons)


def plan_hash(plan, seed):
    return hashlib.sha256(json.dumps([plan, seed], sort_keys=True).encode()).hexdigest()[:16]


# ---------------------------------------------------------------- building

def leaf_expr(leaf, seed):
    c = qi(leaf["column"])
    if leaf["enc"] == "number":
        return "to_jsonb(%s)" % c
    if leaf["enc"] == "string":
        return "to_jsonb(%s::text)" % c
    return ("CASE WHEN (hashtext(%s::text || %s) & 3) = 0 THEN to_jsonb(%s::text) ELSE to_jsonb(%s) END"
            % (c, ql(str(seed)), c, c))


def object_expr(leaves, seed):
    top = OrderedDict()
    for lf in leaves:
        if len(lf["path"]) == 1:
            top[lf["path"][0]] = leaf_expr(lf, seed)
        else:
            top.setdefault(lf["path"][0], OrderedDict())[lf["path"][1]] = leaf_expr(lf, seed)

    def build(d):
        return "jsonb_build_object(%s)" % ", ".join(
            "%s, %s" % (ql(k), build(v) if isinstance(v, dict) else v) for k, v in d.items())
    return "NULLIF(jsonb_strip_nulls(%s), '{}'::jsonb)" % build(top)


def rebuild_select(t, tplan):
    """SELECT giving the original table's columns, in its order, from the repacked table."""
    moved = {lf["column"]: (j["name"], lf) for j in tplan["jsons"] for lf in j["leaves"]}
    cols = []
    for c in t["columns"]:
        if c["name"] in moved:
            j, lf = moved[c["name"]]
            cols.append("CAST(%s #>> %s AS %s) AS %s" % (qi(j), ql("{%s}" % ",".join(lf["path"])),
                                                         lf["type"], qi(c["name"])))
        else:
            cols.append(qi(c["name"]))
    return "SELECT %s FROM %s" % (", ".join(cols), qi(t["name"]))


def table_digest(env, cols_sql, from_sql):
    return q1(env, "SELECT count(*) || ':' || coalesce(sum(hashtextextended(r, 7)::numeric), 0) "
                   "FROM (SELECT ROW(%s)::text AS r FROM %s) s" % (cols_sql, from_sql))


def wait_idle(admin, src, tries=30):
    for _ in range(tries):
        n = q1(admin, "SELECT count(*) FROM pg_stat_activity WHERE datname = %s AND pid <> pg_backend_pid()" % ql(src))
        if n == "0":
            return True
        time.sleep(2)
    return False


def build_database(admin, base_env, src, dst, plan, seed, phash, recreate, rebuild):
    """Create dst from src with the plan applied. Returns 'built', 'reused', or raises."""
    if dst == src:
        raise RuntimeError("the new database would be the source")
    exists = q1(admin, "SELECT 1 FROM pg_database WHERE datname = %s" % ql(dst)) == "1"
    if exists:
        comment = q1(admin, "SELECT shobj_description(oid, 'pg_database') FROM pg_database WHERE datname = %s" % ql(dst))
        if comment == "json_repack plan " + phash and not rebuild:
            return "reused"
        if not (recreate or rebuild):
            raise RuntimeError("database %s exists from another plan or an unfinished run; pass --recreate" % dst)
        q1(admin, "DROP DATABASE %s" % qi(dst))
    if not wait_idle(admin, src):
        raise RuntimeError("source database %s has open connections; not copied" % src)
    q1(admin, "CREATE DATABASE %s TEMPLATE %s" % (qi(dst), qi(src)))
    for cfg in q1(admin, "SELECT unnest(s.setconfig) FROM pg_db_role_setting s JOIN pg_database d "
                         "ON d.oid = s.setdatabase WHERE d.datname = %s AND s.setrole = 0" % ql(src)).splitlines():
        k, v = cfg.split("=", 1)
        q1(admin, "ALTER DATABASE %s SET %s = %s" % (qi(dst), qi(k), ql(v)))
    env = env_for(base_env, dst)
    for tp in plan:
        t = qi(tp["table"])
        moved = [lf["column"] for j in tp["jsons"] for lf in j["leaves"]]
        q1(env, "ALTER TABLE %s %s" % (t, ", ".join("ADD COLUMN %s jsonb" % qi(j["name"]) for j in tp["jsons"])))
        q1(env, "UPDATE %s SET %s" % (t, ", ".join("%s = %s" % (qi(j["name"]), object_expr(j["leaves"], seed))
                                                  for j in tp["jsons"])))
        q1(env, "ALTER TABLE %s %s" % (t, ", ".join("DROP COLUMN %s" % qi(c) for c in moved)))
        q1(env, "VACUUM FULL %s" % t)
        q1(env, "ANALYZE %s" % t)
    q1(admin, "COMMENT ON DATABASE %s IS %s" % (qi(dst), ql("json_repack plan " + phash)))
    return "built"


def check_tables(src_env, dst_env, schema, plan):
    """Each repacked table, rebuilt from its paths, holds the same rows as the original."""
    by_name = {t["name"]: t for t in schema["tables"]}
    bad = []
    for tp in plan:
        t = by_name[tp["table"]]
        cols = ", ".join(qi(c["name"]) for c in t["columns"])
        a = table_digest(src_env, cols, qi(t["name"]))
        b = table_digest(dst_env, cols, "(%s) x" % rebuild_select(t, tp))
        if a != b:
            bad.append("%s: %s vs %s" % (t["name"], a, b))
    return bad


def new_schema(schema, plan, shapes=None):
    """The original schema file with moved columns replaced by json columns."""
    out = json.loads(json.dumps(schema))
    plans = {p["table"]: p for p in plan}
    for t in out["tables"]:
        tp = plans.get(t["name"])
        if not tp:
            continue
        orig = {c["name"]: c for c in t["columns"]}
        moved = {lf["column"] for j in tp["jsons"] for lf in j["leaves"]}
        cols = [c for c in t["columns"] if c["name"] not in moved]
        for j in tp["jsons"]:
            col = OrderedDict(name=j["name"], type="jsonb", nullable=True)
            col["description"] = json_description(j, orig, (shapes or {}).get((t["name"], j["name"])))
            cols.append(col)
        t["columns"] = cols
    return out


def json_description(j, orig, shape):
    """The json column's keys, as the catalog's sample saw them, with the original descriptions."""
    seen = {tuple(p["path"]): p for p in (shape or {}).get("paths", [])}
    parts = []
    for lf in j["leaves"]:
        p = seen.get(tuple(lf["path"]))
        if shape is not None and p is None:
            continue                     # no sampled value holds it: not offered
        bits = []
        if p:
            bits.append("|".join(p["types"]) or "null")
            if p.get("missing") or p.get("null"):
                bits.append("may be absent")
        head = ".".join(lf["path"]) + (" (%s)" % ", ".join(bits) if bits else "")
        c = orig[lf["column"]]
        d = (c.get("description") or "").strip()
        if len(d) > LEAF_DESC_CHARS:
            d = d[:LEAF_DESC_CHARS - 3].rstrip() + "..."
        if c.get("values"):
            d = (d + "; " if d else "") + "values: " + ", ".join("'%s'" % v for v in c["values"])
        parts.append(head + (": " + d if d else ""))
    return "JSON object. Keys: " + "; ".join(parts)


def catalog_merge(pipette, env, path):
    p = subprocess.run([pipette, "catalog", "--conn", conninfo(env), "--merge", path],
                       capture_output=True, text=True, timeout=600)
    if p.returncode != 0:
        raise RuntimeError("pipette catalog failed: " + (p.stderr or p.stdout).strip()[:1000])
    if p.stderr.strip():
        print("  pipette catalog: " + p.stderr.strip()[:500], file=sys.stderr)
    return json.loads(p.stdout, object_pairs_hook=OrderedDict)


# ---------------------------------------------------------------- main

def schema_file(q, questions_path, src_root):
    p = os.path.join(src_root, q["schema"])
    if os.path.isfile(p):
        return p
    p = os.path.join(os.path.dirname(questions_path), "schemas", os.path.basename(q["schema"]))
    if os.path.isfile(p):
        return p
    raise SystemExit("%s: schema file %s not found" % (q["id"], q["schema"]))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--questions", default="bird/train/questions.jsonl",
                    help="BIRD train questions (build_split.py), relative to the harness or absolute")
    ap.add_argument("--schema-root", help="where the questions' `schema` paths are relative to "
                    "(default: the harness the questions file is in, else this one)")
    ap.add_argument("--out", default="bird/train_json", help="output directory, relative to the harness or absolute")
    ap.add_argument("--dbs", help="comma-separated db_ids (default: every database of the questions)")
    ap.add_argument("--max-db-mb", type=int, default=2000, help="skip source databases larger than this (0: no limit)")
    ap.add_argument("--max-tables", type=int, default=3, help="most tables repacked per database")
    ap.add_argument("--max-leaves", type=int, default=12, help="most columns moved per table")
    ap.add_argument("--suffix", default="_j")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--timeout-ms", type=int, default=60000, help="per gold query; a timeout drops the question")
    ap.add_argument("--pipette-bin", default=os.environ.get("PIPETTE_BIN", "pipette"))
    ap.add_argument("--recreate", action="store_true",
                    help="rebuild a new database that exists from another plan (one from the same plan is reused)")
    ap.add_argument("--rebuild", action="store_true", help="rebuild every new database, even one from the same plan")
    ap.add_argument("--db-user", default="pipette_reader",
                    help="the read-only role every check and catalog read runs as (setup_bird.py reader); '' = the connection's")
    ap.add_argument("--plan-only", action="store_true", help="print the plan; build nothing")
    ap.add_argument("--drop", action="store_true", help="drop the new databases of --dbs (or all) and exit")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    base = pg_scratch.conn_env(a)
    admin = env_for(base, "postgres")
    reader = dict(base, PGUSER=a.db_user) if a.db_user else base
    if not a.suffix or not re.match(r"^[a-z0-9_]+$", a.suffix):
        raise SystemExit("--suffix must be a non-empty run of [a-z0-9_]")
    qpath = a.questions if os.path.isabs(a.questions) else os.path.join(HARNESS, a.questions)
    out = a.out if os.path.isabs(a.out) else os.path.join(HARNESS, a.out)
    src_root = a.schema_root or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(qpath))))
    rel_out = os.path.relpath(out, HARNESS)

    with open(qpath) as f:
        questions = [json.loads(l, object_pairs_hook=OrderedDict) for l in f if l.strip()]
    by_db = OrderedDict()
    for q in questions:
        by_db.setdefault(q["set"], []).append(q)
    wanted = list(by_db) if not a.dbs else [d.strip() for d in a.dbs.split(",") if d.strip()]
    for d in wanted:
        if d not in by_db:
            raise SystemExit("no questions for database %s" % d)

    if a.drop:
        for d in wanted:
            src = by_db[d][0]["dbname"]
            dst = src + a.suffix
            if dst == src or not q1(admin, "SELECT shobj_description(oid, 'pg_database') FROM pg_database "
                                           "WHERE datname = %s" % ql(dst)).startswith("json_repack plan "):
                print("not dropped (not made by this script):", dst)
                continue
            q1(admin, "DROP DATABASE IF EXISTS %s" % qi(dst))
            print("dropped", dst)
        return

    os.makedirs(os.path.join(out, "schemas"), exist_ok=True)
    data_dir = q1(admin, "SHOW data_directory")
    df0 = os.statvfs(data_dir)
    report = OrderedDict(seed=a.seed, databases=OrderedDict(), skipped=OrderedDict())
    kept_all, dropped_all = [], []
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=max(1, a.jobs))
    t_start = time.time()

    for d in wanted:
        qs = by_db[d]
        src = qs[0]["dbname"]
        dst = src + a.suffix
        size = int(q1(admin, "SELECT coalesce(pg_database_size(%s), 0)" % ql(src)) or 0)
        if a.max_db_mb and size > a.max_db_mb * 1048576:
            report["skipped"][d] = "source is %d MB (> --max-db-mb %d)" % (size // 1048576, a.max_db_mb)
            print("%s: skipped, %d MB" % (d, size // 1048576), flush=True)
            continue
        with open(schema_file(qs[0], qpath, src_root)) as f:
            schema = json.load(f, object_pairs_hook=OrderedDict)
        tables = {t["name"].lower(): {"name": t["name"], "cols": {c["name"].lower(): c["name"] for c in t["columns"]}}
                  for t in schema["tables"]}
        known = {}
        for t in tables.values():
            known.update(t["cols"])
        for t in tables.values():
            known[t["name"].lower()] = t["name"]
        src_env = env_for(reader, src)

        # 1. what the gold queries read and join on
        adapted = {q["id"]: adapt(q["gold_sql_sqlite"], known) for q in qs}
        infos = {q["id"]: analyse(adapted[q["id"]], tables) for q in qs}
        uses, joins = Counter(), set()
        for q in qs:
            uses.update(infos[q["id"]]["uses"])
            joins |= infos[q["id"]]["joins"]
        indexed = indexed_columns(src_env)
        sparse = sparse_columns(src_env, schema)
        plan = plan_database(schema, uses, joins, indexed, sparse, a.seed, a.max_tables, a.max_leaves)
        if not plan:
            report["skipped"][d] = "no table has two columns that may move"
            print("%s: skipped, nothing to move" % d, flush=True)
            continue
        if a.plan_only:
            print(json.dumps({d: plan}, indent=1))
            continue
        phash = plan_hash(plan, a.seed)

        # 2. the copy, and the table check
        try:
            how = build_database(admin, base, src, dst, plan, a.seed, phash, a.recreate, a.rebuild)
        except RuntimeError as e:
            report["skipped"][d] = str(e)[:500]
            print("%s: skipped, %s" % (d, str(e)[:300]), flush=True)
            continue
        dst_env = env_for(reader, dst)
        bad = check_tables(src_env, dst_env, schema, plan)
        if bad:
            q1(admin, "DROP DATABASE %s" % qi(dst))
            report["skipped"][d] = "a rebuilt table differs: " + "; ".join(bad)
            print("%s: DROPPED, a rebuilt table differs: %s" % (d, bad), flush=True)
            continue

        # 3. the schema file and the catalog's json structure
        spath = os.path.join(out, "schemas", d + ".json")
        with open(spath, "w") as f:
            json.dump(new_schema(schema, plan), f, indent=1, ensure_ascii=False)
        merged = catalog_merge(a.pipette_bin, dst_env, spath)
        shapes = {}
        for t in merged["tables"]:
            for c in t["columns"]:
                if c.get("json"):
                    shapes[(t["name"], c["name"])] = c["json"]
        final = new_schema(schema, plan, shapes)
        for t in final["tables"]:
            for c in t["columns"]:
                if (t["name"], c["name"]) in shapes:
                    c["json"] = shapes[(t["name"], c["name"])]
        # a moved column the catalog's sample holds no value of: its questions are dropped
        unsampled = set()
        for tp in plan:
            for j in tp["jsons"]:
                held = {tuple(p["path"]) for p in shapes.get((tp["table"], j["name"]), {}).get("paths", [])}
                for lf in j["leaves"]:
                    if tuple(lf["path"]) not in held:
                        unsampled.add(".".join([tp["table"], j["name"]] + lf["path"]))
        with open(spath, "w") as f:
            json.dump(final, f, indent=1, ensure_ascii=False)
            f.write("\n")

        # 4. every question that reads a repacked table, on the new database
        by_name = {t["name"]: t for t in schema["tables"]}
        rebuild = {tp["table"].lower(): {"name": tp["table"], "sql": rebuild_select(by_name[tp["table"]], tp)}
                   for tp in plan}
        leaf_of = {(tp["table"].lower(), lf["column"].lower()): (tp["table"], j["name"], lf)
                   for tp in plan for j in tp["jsons"] for lf in j["leaves"]}

        def check(q):
            """(status, checked SQL or diagnostic, json paths named). Every question is run on the new
            database and kept only if it gives the gold rows there, and the same with ties kept."""
            info = infos[q["id"]]
            touches = bool(info["read"] & set(rebuild))
            named = sorted({".".join([leaf_of[u][0], leaf_of[u][1]] + leaf_of[u][2]["path"])
                            for u in info["uses"] if u in leaf_of})
            if info["star"] & set(rebuild):
                return "star", "reads * of a repacked table", named
            if any(p in unsampled for p in named):
                return "key_unsampled", "names a key the catalog sample does not list", named
            ctoks, shimmed = compat(adapted[q["id"]])
            sql = rewrite(ctoks, info, rebuild) if touches else render(ctoks)
            res = run_sql(dst_env, sql, a.timeout_ms)
            ok, why = matches(q, res)
            if not ok:
                src_ok, src_why = matches(q, run_sql(src_env, render(ctoks), a.timeout_ms))
                if is_timeout(why) or is_timeout(src_why):
                    return "timeout", why, named
                if not src_ok:
                    return "gold_not_pg", why, named
                if not touches:
                    return "differs_on_copy", why, named
                return ("rewrite_error" if why.startswith("ERROR") else "rewrite_differs"), why, named
            vt = ties_variant(ctoks)
            if vt is not None:
                vres = run_sql(dst_env, rewrite(vt, info, rebuild) if touches else render(vt), a.timeout_ms)
                if vres["status"] != "ok":
                    return ("timeout" if is_timeout(vres["diagnostic"]) else "limit_ties"), vres["diagnostic"][:300], named
                same, _ = scoring.compare(res["rows"], vres["rows"], False, as_set=q.get("compare") == "set")
                if not same:
                    return "limit_ties", "LIMIT cuts through tied rows: %d rows with ties kept" % len(vres["rows"]), named
            return "verified", None if shimmed else sql, named

        results = list(pool.map(check, qs))
        counts = Counter()
        for q, (status, extra, named) in zip(qs, results):
            counts[status] += 1
            rec = OrderedDict((k, v) for k, v in q.items())
            rec["id"] = q["id"] + a.suffix
            rec["schema"] = os.path.join(rel_out, "schemas", d + ".json")
            rec["dbname"] = dst
            rec["json_paths"] = named
            if status == "verified":
                if extra:
                    rec["gold_sql_j"] = extra
                kept_all.append(rec)
            else:
                dropped_all.append(OrderedDict(id=rec["id"], set=d, reason=status, diagnostic=(extra or "")[:300],
                                               json_paths=named))
        dsize = int(q1(admin, "SELECT pg_database_size(%s)" % ql(dst)))
        moved = sum(len(j["leaves"]) for tp in plan for j in tp["jsons"])
        report["databases"][d] = OrderedDict(
            source=src, database=dst, build=how, source_mb=round(size / 1048576, 1), mb=round(dsize / 1048576, 1),
            tables=[OrderedDict(table=tp["table"], json=OrderedDict(
                (j["name"], [OrderedDict(column=lf["column"], path=".".join(lf["path"]), enc=lf["enc"])
                             for lf in j["leaves"]]) for j in tp["jsons"])) for tp in plan],
            columns_moved=moved, keys_unsampled=sorted(unsampled), questions=dict(counts),
            questions_with_json=sum(1 for s_, _, n in results if s_ == "verified" and n))
        print("%s: %s, %d tables, %d columns moved, %.0f MB; questions %s (%.0f s)"
              % (d, how, len(plan), moved, dsize / 1048576, dict(counts), time.time() - t_start), flush=True)

    pool.shutdown()
    if a.plan_only:
        return
    for name, rows in (("questions.jsonl", kept_all), ("dropped.jsonl", dropped_all)):
        with open(os.path.join(out, name), "w") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
    dbs = report["databases"]
    total = Counter()
    for v in dbs.values():
        total.update(v["questions"])
    df1 = os.statvfs(data_dir)
    report["summary"] = OrderedDict(
        databases=len(dbs), tables=sum(len(v["tables"]) for v in dbs.values()),
        columns_moved=sum(v["columns_moved"] for v in dbs.values()),
        questions_kept=len(kept_all), questions_dropped=len(dropped_all),
        questions_with_json=sum(1 for r in kept_all if r["json_paths"]), by_status=dict(total),
        new_databases_mb=round(sum(v["mb"] for v in dbs.values()), 1),
        filesystem_free_change_mb=round((df1.f_bavail - df0.f_bavail) * df1.f_frsize / 1048576, 1))
    with open(os.path.join(out, "report.json"), "w") as f:
        json.dump(report, f, indent=1, ensure_ascii=False)
        f.write("\n")
    json.dump(OrderedDict(summary=report["summary"], skipped=report["skipped"]), sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    main()
