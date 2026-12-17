#!/usr/bin/env python3
"""Generate the BIRD Mini-Dev question set and its per-database schema files.

    python3 bird/build_bird.py --minidev DIR [conn flags]        # everything
    python3 bird/build_bird.py --minidev DIR --only schemas      # or: --only questions

DIR is the `MINIDEV` directory of the download (it holds mini_dev_postgresql.json,
dev_tables.json and dev_databases/). The database is the one setup_bird.py loaded;
connection flags are the libpq ones (see pg_scratch.py), e.g. from
`eval "$(python3 bird/setup_bird.py env ROOT)"`.

Written next to this script (all of it derived from BIRD, CC BY-SA 4.0, and
therefore listed in .gitignore, not committed):

  schemas/<db_id>.json  one per BIRD database, in the format of fixture/schema.json, read from
                        the PostgreSQL catalog: columns, types, nullability, primary keys, unique
                        indexes, foreign keys; column descriptions from the description CSVs;
                        `values` for a text column with at most 12 distinct values over at least
                        twice as many rows. `sql_name` is set where a name needs double quotes.
  questions.jsonl       the questions whose gold query ran, returned rows, and returned the same
                        rows again (once more, and once without parallel workers), in the harness's format (`"compare": "set"`, `float_tolerance`)
  excluded.jsonl        the others, with the reason
  gold_check.jsonl      what each gold query did (status, rows, seconds)
  report.json           counts and oddities (also printed)

The downloaded files are only parsed (JSON, CSV); nothing in them is executed
except each question's gold query, which runs read-only through the SQL executor.
"""
import argparse
import concurrent.futures
import csv
import io
import json
import os
import re
import subprocess
import sys
import time
from collections import Counter, OrderedDict

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, ROOT)
sys.path.insert(0, os.path.join(ROOT, "executors"))
import pg_scratch            # noqa: E402
import scoring               # noqa: E402
import sql_psql              # noqa: E402

MAX_VALUES = 12              # a text column with at most this many distinct values gets a `values` list
MAX_VALUE_CHARS = 80         # ... unless one of them is longer than this
MAX_DESCRIPTION_CHARS = 300


def query(env, sql):
    """Rows of a query as a list of dicts."""
    p = subprocess.run(["psql", "-X", "-q", "-At", "-v", "ON_ERROR_STOP=1", "-c",
                        "select coalesce(json_agg(t), '[]') from (%s) t" % sql],
                       env=env, capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit("catalog query failed (%s): %s" % (pg_scratch.describe(env), p.stderr.strip()))
    return json.loads(p.stdout)


def qi(name):
    return '"' + name.replace('"', '""') + '"'


# --------------------------------------------------------------------------- the loaded catalog

def read_catalog(env):
    tables = OrderedDict()
    for r in query(env, """
            select c.relname, quote_ident(c.relname) as quoted, c.reltuples::bigint as rows,
                   a.attname, quote_ident(a.attname) as att_quoted, a.attnotnull,
                   format_type(a.atttypid, a.atttypmod) as type
            from pg_class c join pg_attribute a on a.attrelid = c.oid
            where c.relnamespace = 'public'::regnamespace and c.relkind = 'r'
              and a.attnum > 0 and not a.attisdropped
            order by c.relname, a.attnum"""):
        t = tables.setdefault(r["relname"], {"name": r["relname"], "quoted": r["quoted"], "rows": r["rows"],
                                             "columns": [], "primary_key": [], "unique": [],
                                             "foreign_keys": []})
        t["columns"].append({"name": r["attname"], "quoted": r["att_quoted"], "type": r["type"],
                             "nullable": not r["attnotnull"]})
    cols = "(select array_agg(a.attname order by k.ord) from unnest(%s) with ordinality k(attnum, ord) " \
           "join pg_attribute a on a.attrelid = %s and a.attnum = k.attnum)"
    for r in query(env, """
            select c.relname, i.indisprimary, %s as columns
            from pg_index i join pg_class c on c.oid = i.indrelid
            where c.relnamespace = 'public'::regnamespace and i.indisunique
              and i.indpred is null and i.indexprs is null
            order by c.relname, i.indexrelid""" % (cols % ("i.indkey::int2[]", "c.oid"))):
        t = tables[r["relname"]]
        if r["indisprimary"]:
            t["primary_key"] = r["columns"]
        elif r["columns"] not in t["unique"]:
            t["unique"].append(r["columns"])
    for t in tables.values():
        t["unique"] = [u for u in t["unique"] if u != t["primary_key"]]
    for r in query(env, """
            select c.relname, f.relname as ref_table, %s as columns, %s as ref_columns
            from pg_constraint k join pg_class c on c.oid = k.conrelid join pg_class f on f.oid = k.confrelid
            where k.contype = 'f' and k.connamespace = 'public'::regnamespace
            order by c.relname, k.conname""" % (cols % ("k.conkey", "c.oid"), cols % ("k.confkey", "f.oid"))):
        tables[r["relname"]]["foreign_keys"].append(
            {"columns": r["columns"], "references": {"table": r["ref_table"], "columns": r["ref_columns"]}})
    return tables


def profile_text_columns(env, t):
    """For each text column: its distinct values when there are few, and whether it holds dates."""
    out = {}
    text = [c for c in t["columns"] if c["type"] in ("text", "character varying", "character")
            or c["type"].startswith("character")]
    if not text:
        return out
    tn = "public." + qi(t["name"])
    parts = []
    for i, c in enumerate(text):
        cn = qi(c["name"])
        parts.append(
            "(select json_build_object("
            "'n', (select count(%(c)s) from %(t)s), "
            "'vals', (select json_agg(json_build_array(v, n) order by n desc, v) from "
            "  (select %(c)s as v, count(*) as n from %(t)s where %(c)s in "
            "     (select distinct %(c)s from %(t)s where %(c)s is not null limit %(m)d) group by 1) d), "
            "'distinct_capped', (select count(*) from (select distinct %(c)s from %(t)s "
            "     where %(c)s is not null limit %(m)d) d), "
            "'dates', (select count(*) filter (where v ~ '^\\d{4}-\\d{1,2}-\\d{1,2}([ T]|$)') = count(*) "
            "          and count(*) > 0 from (select %(c)s as v from %(t)s where %(c)s is not null "
            "          limit 500) s))) as c%(i)d" % {"c": cn, "t": tn, "m": MAX_VALUES + 1, "i": i})
    row = query(env, "select " + ", ".join(parts))[0]
    for i, c in enumerate(text):
        out[c["name"]] = row["c%d" % i]
    return out


# --------------------------------------------------------------------------- BIRD's own files

def read_text(path):
    with open(path, "rb") as f:
        raw = f.read()
    for enc in ("utf-8-sig", "cp1252"):
        try:
            return raw.decode(enc)
        except UnicodeDecodeError:
            pass
    return raw.decode("latin-1")


def clean(s):
    s = re.sub(r"\s+", " ", "".join(ch if ch.isprintable() or ch.isspace() else " " for ch in (s or "")))
    return s.strip()


def norm(name):
    return (name or "").strip().lower()


def read_descriptions(directory):
    """{table file stem (lower): {column (lower): description}} from database_description/*.csv."""
    out = {}
    if not os.path.isdir(directory):
        return out
    for fn in sorted(os.listdir(directory)):
        if not fn.lower().endswith(".csv"):
            continue
        rows = list(csv.reader(io.StringIO(read_text(os.path.join(directory, fn)))))
        if not rows:
            continue
        head = [norm(h) for h in rows[0]]

        def cell(r, name):
            return r[head.index(name)] if name in head and head.index(name) < len(r) else ""
        d = {}
        for r in rows[1:]:
            orig = cell(r, "original_column_name")
            if not norm(orig):
                continue
            desc = clean(cell(r, "column_description"))
            alias = clean(cell(r, "column_name"))
            if not desc and norm(alias) != norm(orig):
                desc = alias
            if norm(desc) == norm(orig):
                desc = ""                      # a description that only repeats the name
            value = clean(cell(r, "value_description"))
            if norm(value) in norm(desc):
                value = ""
            text = "; ".join(x for x in (desc, value) if x)
            if len(text) > MAX_DESCRIPTION_CHARS:
                text = text[:MAX_DESCRIPTION_CHARS - 1].rstrip() + "…"
            if text:
                d[norm(orig)] = text
        out[norm(os.path.splitext(fn)[0])] = d
    return out


# --------------------------------------------------------------------------- schemas

def build_schemas(env, minidev, out_dir):
    with open(os.path.join(minidev, "dev_tables.json")) as f:
        dev = json.load(f)
    cat = read_catalog(env)
    by_lower = {}
    for name in cat:
        by_lower.setdefault(name.lower(), []).append(name)
    report = OrderedDict(databases=OrderedDict(), oddities=OrderedDict())
    owner = {}                                   # pg table -> db_id
    clashes, missing = [], []
    for d in dev:
        for orig in d["table_names_original"]:
            hits = by_lower.get(orig.lower(), [])
            if len(hits) != 1:
                missing.append("%s.%s: %d tables of that name in PostgreSQL" % (d["db_id"], orig, len(hits)))
                continue
            if hits[0] in owner:
                clashes.append("%s: claimed by %s and %s" % (hits[0], owner[hits[0]], d["db_id"]))
                continue
            owner[hits[0]] = d["db_id"]
    report["oddities"]["tables_in_dump_in_no_database"] = sorted(set(cat) - set(owner))
    report["oddities"]["table_name_clashes_between_databases"] = clashes
    report["oddities"]["tables_of_dev_tables_json_not_found"] = missing

    os.makedirs(out_dir, exist_ok=True)
    for d in dev:
        db = d["db_id"]
        descs = read_descriptions(os.path.join(minidev, "dev_databases", db, "database_description"))
        rep = OrderedDict(tables=0, columns=0, rows=0, foreign_keys=0, foreign_keys_in_dev_tables_json=len(
            d["foreign_keys"]), tables_without_primary_key=[], unique_indexes=0, renamed_tables=[],
            renamed_columns=0, renamed_columns_examples=[], columns_only_in_dev_tables_json=[],
            columns_only_in_postgresql=[], quoted_tables=[], quoted_columns=[], foreign_keys_dropped=[],
            foreign_keys_to_a_nullable_unique_column=[], columns_with_values=0, values_skipped_long=[], text_columns_holding_dates=[],
            columns_without_description=[], description_files_unmatched=[], column_types=Counter())
        tables = []
        used_desc = set()
        for ti, orig in enumerate(d["table_names_original"]):
            pg = next((n for n in by_lower.get(orig.lower(), []) if owner.get(n) == db), None)
            if pg is None:
                continue
            t = cat[pg]
            if pg != orig:
                rep["renamed_tables"].append("%s -> %s" % (orig, pg))
            if t["quoted"] != pg:
                rep["quoted_tables"].append(pg)
            dev_cols = [c for i, c in d["column_names_original"] if i == ti]
            pg_lower = {c["name"].lower(): c["name"] for c in t["columns"]}
            for c in dev_cols:
                if c.lower() not in pg_lower:
                    rep["columns_only_in_dev_tables_json"].append("%s.%s" % (orig, c))
                elif pg_lower[c.lower()] != c:
                    rep["renamed_columns"] += 1
                    if len(rep["renamed_columns_examples"]) < 5:
                        rep["renamed_columns_examples"].append("%s.%s -> %s" % (orig, c, pg_lower[c.lower()]))
            rep["columns_only_in_postgresql"] += [
                "%s.%s" % (pg, n) for low, n in pg_lower.items() if low not in {c.lower() for c in dev_cols}]
            prof = profile_text_columns(env, t)
            desc = descs.get(orig.lower(), {})
            used_desc.add(orig.lower())
            cols = []
            for c in t["columns"]:
                col = OrderedDict(name=c["name"])
                if c["quoted"] != c["name"]:
                    col["sql_name"] = c["quoted"]
                    rep["quoted_columns"].append("%s.%s" % (pg, c["name"]))
                col["type"] = c["type"]
                col["nullable"] = c["nullable"]
                rep["column_types"][c["type"]] += 1
                if c["name"].lower() in desc:
                    col["description"] = desc[c["name"].lower()]
                else:
                    rep["columns_without_description"].append("%s.%s" % (pg, c["name"]))
                p = prof.get(c["name"])
                if p:
                    vals = p["vals"] or []
                    if 0 < p["distinct_capped"] <= MAX_VALUES and p["n"] >= 2 * len(vals):
                        if any(len(v) > MAX_VALUE_CHARS for v, _ in vals):
                            rep["values_skipped_long"].append("%s.%s" % (pg, c["name"]))
                        else:
                            col["values"] = [v for v, _ in vals]
                            rep["columns_with_values"] += 1
                    if p["dates"]:
                        rep["text_columns_holding_dates"].append("%s.%s" % (pg, c["name"]))
                cols.append(col)
            fks = []
            for f in t["foreign_keys"]:
                if owner.get(f["references"]["table"]) != db:
                    rep["foreign_keys_dropped"].append("%s(%s) -> %s: the referenced table is in another database"
                                                       % (pg, ", ".join(f["columns"]), f["references"]["table"]))
                    continue
                fks.append(f)
                ref = cat[f["references"]["table"]]
                nullable = {c["name"] for c in ref["columns"] if c["nullable"]}
                if f["references"]["columns"] != ref["primary_key"] and nullable & set(f["references"]["columns"]):
                    # Unique but not NOT NULL: not a key by declaration, so "at most one row" is not known.
                    rep["foreign_keys_to_a_nullable_unique_column"].append(
                        "%s(%s) -> %s(%s)" % (pg, ", ".join(f["columns"]), ref["name"],
                                              ", ".join(f["references"]["columns"])))
            table = OrderedDict(name=pg)
            if t["quoted"] != pg:
                table["sql_name"] = t["quoted"]
            table.update(description="", original_name=orig, rows=t["rows"], columns=cols,
                         primary_key=t["primary_key"], unique=t["unique"], foreign_keys=fks)
            tables.append(table)
            rep["tables"] += 1
            rep["columns"] += len(cols)
            rep["rows"] += t["rows"]
            rep["foreign_keys"] += len(fks)
            rep["unique_indexes"] += len(t["unique"])
            if not t["primary_key"]:
                rep["tables_without_primary_key"].append(
                    pg + (" (unique: %s)" % "; ".join(", ".join(u) for u in t["unique"]) if t["unique"] else ""))
        rep["description_files_unmatched"] = sorted(set(descs) - used_desc)
        rep["column_types"] = dict(rep["column_types"])
        schema = OrderedDict(dialect="postgresql", db_id=db, notes=[], tables=tables)
        with open(os.path.join(out_dir, db + ".json"), "w") as f:
            json.dump(schema, f, indent=1, ensure_ascii=False)
            f.write("\n")
        report["databases"][db] = rep
    return report


# --------------------------------------------------------------------------- questions

def check_gold(sql, env, timeout_ms, tol):
    t0 = time.time()
    r = sql_psql.run(sql, env, timeout_ms)
    out = OrderedDict(status="ok", rows=None, deterministic=None, seconds=round(time.time() - t0, 2))
    if r["status"] != "ok":
        timed_out = "statement timeout" in r["diagnostic"] or "timed out" in r["diagnostic"]
        out.update(status="timeout" if timed_out else "error", diagnostic=r["diagnostic"][:500])
        return out
    out["rows"] = len(r["rows"])
    # Run it again as it is, and once without parallel workers: a sum over `real` values depends on
    # the order of summation, so a parallel plan can return a different number each time.
    serial = dict(env, PGOPTIONS=(env.get("PGOPTIONS", "") + " -c max_parallel_workers_per_gather=0").strip())
    runs = [sql_psql.run(sql, env, timeout_ms), sql_psql.run(sql, serial, timeout_ms)]

    def same(**kw):
        return all(x["status"] == "ok" and scoring.compare(r["rows"], x["rows"], False, **kw)[0] for x in runs)
    out["deterministic"] = same(as_set=True, float_tolerance=tol)
    out["same_to_6_decimals"] = same(as_set=True)
    out["same_multiset"] = same(float_tolerance=tol)
    out["distinct_rows"] = len(set(scoring.canon_rows(r["rows"])))
    if out["rows"] == 0:
        out["status"] = "empty"
    elif not out["deterministic"]:
        out["status"] = "nondeterministic"
    return out


def build_questions(env, minidev, out_dir, timeout_ms, jobs, tol):
    with open(os.path.join(minidev, "mini_dev_postgresql.json")) as f:
        src = json.load(f)
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        checks = list(pool.map(lambda q: check_gold(q["SQL"], env, timeout_ms, tol), src))
    kept, excluded, log = [], [], []
    for q, c in zip(src, checks):
        text = q["question"].strip()
        if (q.get("evidence") or "").strip():
            text += "\nHint: " + q["evidence"].strip()
        rec = OrderedDict(id="bird_%s" % q["question_id"], set=q["db_id"], category=q["db_id"],
                          difficulty=q["difficulty"], schema="bird/schemas/%s.json" % q["db_id"],
                          question=text, gold_sql=q["SQL"], ordered=False, compare="set")
        if tol:
            rec["float_tolerance"] = tol
        log.append(OrderedDict(id=rec["id"], category=q["db_id"], **c))
        if c["status"] == "ok":
            kept.append(rec)
        else:
            reason = {"empty": "gold returns no rows", "timeout": "gold timed out (%d ms)" % timeout_ms,
                      "nondeterministic": "gold returned different rows when run again "
                                          "(once more, and once without parallel workers)"}.get(
                c["status"], "gold failed: %s" % c.get("diagnostic"))
            excluded.append(OrderedDict(rec, reason=reason))
    for name, rows in (("questions.jsonl", kept), ("excluded.jsonl", excluded), ("gold_check.jsonl", log)):
        with open(os.path.join(out_dir, name), "w") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
    slow = sorted((c for c in log if c["seconds"] > 5), key=lambda c: -c["seconds"])
    return OrderedDict(
        total=len(src), kept=len(kept), excluded=len(excluded),
        excluded_by_reason=dict(Counter(c["status"] for c in log if c["status"] != "ok")),
        excluded_ids=OrderedDict((e["id"], e["reason"][:200]) for e in excluded),
        kept_by_database=dict(Counter(q["category"] for q in kept)),
        kept_by_difficulty=dict(Counter(q["difficulty"] for q in kept)),
        kept_with_duplicate_rows=sum(1 for c in log if c["status"] == "ok" and c["distinct_rows"] != c["rows"]),
        kept_stable_only_with_float_tolerance=[c["id"] for c in log if c["status"] == "ok"
                                               and not c["same_to_6_decimals"]],
        kept_stable_only_as_a_set=sum(1 for c in log if c["status"] == "ok" and not c["same_multiset"]),
        gold_slower_than_5s=OrderedDict((c["id"], c["seconds"]) for c in slow))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--minidev", required=True, help="the MINIDEV directory of the BIRD Mini-Dev download")
    ap.add_argument("--only", choices=["schemas", "questions"])
    ap.add_argument("--timeout-ms", type=int, default=30000, help="statement timeout for a gold query")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--float-tolerance", type=float, default=1e-5,
                    help="written to each question as `float_tolerance` (see scoring.py); 0 for none. "
                         "BIRD's PostgreSQL edition stores decimals as `real` (default 1e-5)")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    env = pg_scratch.conn_env(a)
    path = os.path.join(HERE, "report.json")
    report = OrderedDict()
    if os.path.exists(path):
        with open(path) as f:
            report = json.load(f, object_pairs_hook=OrderedDict)
    if a.only != "questions":
        report["schemas"] = build_schemas(env, a.minidev, os.path.join(HERE, "schemas"))
    if a.only != "schemas":
        report["questions"] = build_questions(env, a.minidev, HERE, a.timeout_ms, a.jobs, a.float_tolerance)
    with open(path, "w") as f:
        json.dump(report, f, indent=1, ensure_ascii=False)
        f.write("\n")
    json.dump(report, sys.stdout, indent=1, ensure_ascii=False)
    print()


if __name__ == "__main__":
    main()
