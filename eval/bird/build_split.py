#!/usr/bin/env python3
"""Question sets and schema files for a BIRD split (train, or dev minus Mini-Dev), per database.

    python3 -I bird/build_split.py --split train --json DIR/train.json --tables DIR/train_tables.json \\
        --sqlite-root DIR/train_databases --prefix bt_ --out bird/train [--exclude-minidev MINIDEV] [conn flags]

The databases must already be loaded by convert_sqlite.py, one PostgreSQL database per BIRD
database (<prefix><db_id>). Schema files are read from each, as build_bird.py reads Mini-Dev's,
with column descriptions from the split's database_description CSVs.

Gold answers come from BIRD's gold SQL run on the ORIGINAL SQLite database, read-only, because
the gold SQL is written in SQLite's dialect. Each question carries its rows as `gold_rows`, and
its PostgreSQL database as `dbname`; run_eval.py uses both. A question is excluded when its gold
query fails, times out, returns no rows or more than 20,000. Rows are compared as sets
(`"compare": "set"`), as BIRD scores.

--exclude-minidev drops the questions of BIRD Mini-Dev (matched by database and question text),
for the held-out dev set.

Written under --out (derived from BIRD, CC BY-SA 4.0; gitignored, never committed):
  schemas/<db_id>.json, questions.jsonl, excluded.jsonl, report.json
Run with `python3 -I`: the downloaded files are only parsed and queried, never executed.
"""
import argparse
import concurrent.futures
import json
import os
import re
import sqlite3
import sys
import time
from collections import Counter, OrderedDict

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)
import build_bird            # noqa: E402
import pg_scratch            # noqa: E402

MAX_ROWS = 20000


def norm_text(s):
    return re.sub(r"\s+", " ", (s or "").strip().lower())


def sqlite_value(v):
    """A SQLite value as the PostgreSQL executor prints one: text, or None for NULL."""
    if v is None:
        return None
    if isinstance(v, bytes):
        return v.decode("utf-8", errors="replace")
    if isinstance(v, float):
        return repr(v)
    return str(v)


def run_gold(path, sql, timeout_s):
    con = sqlite3.connect("file:%s?mode=ro" % path, uri=True, check_same_thread=False)
    con.text_factory = lambda b: b.decode("utf-8", errors="replace")
    deadline = time.time() + timeout_s
    con.set_progress_handler(lambda: 1 if time.time() > deadline else 0, 100000)
    t0 = time.time()
    try:
        cur = con.execute(sql)
        rows = cur.fetchmany(MAX_ROWS + 1)
    except sqlite3.Error as e:
        msg = str(e)
        return {"status": "timeout" if "interrupted" in msg else "error", "diagnostic": msg[:300],
                "seconds": round(time.time() - t0, 2)}
    finally:
        con.close()
    out = {"status": "ok", "seconds": round(time.time() - t0, 2), "rows": len(rows)}
    if not rows:
        out["status"] = "empty"
    elif len(rows) > MAX_ROWS:
        out["status"] = "too_many_rows"
    else:
        out["gold_rows"] = [[sqlite_value(v) for v in r] for r in rows]
    return out


def build_schemas(env_base, prefix, tables_json, sqlite_root, out_dir):
    """One schema file per database, in the format build_bird.py writes for Mini-Dev."""
    os.makedirs(out_dir, exist_ok=True)
    report = OrderedDict()
    for d in tables_json:
        db = d["db_id"]
        env = dict(env_base, PGDATABASE=prefix + db.lower())
        try:
            cat = build_bird.read_catalog(env)
        except SystemExit as e:
            report[db] = {"error": str(e)[:300]}
            continue
        descs = build_bird.read_descriptions(os.path.join(sqlite_root, db, "database_description"))
        by_lower = {n.lower(): n for n in cat}
        tables = []
        rep = OrderedDict(tables=0, columns=0, foreign_keys=0, columns_with_values=0,
                          tables_not_found=[], columns_without_description=0)
        for orig in d["table_names_original"]:
            pg = by_lower.get(orig.lower()) or by_lower.get(orig.lower().replace(" ", "_"))
            if pg is None:
                rep["tables_not_found"].append(orig)
                continue
            t = cat[pg]
            prof = build_bird.profile_text_columns(env, t)
            desc = descs.get(orig.lower(), {})
            cols = []
            for c in t["columns"]:
                col = OrderedDict(name=c["name"])
                if c["quoted"] != c["name"]:
                    col["sql_name"] = c["quoted"]
                col["type"] = c["type"]
                col["nullable"] = c["nullable"]
                if c["name"].lower() in desc:
                    col["description"] = desc[c["name"].lower()]
                else:
                    rep["columns_without_description"] += 1
                p = prof.get(c["name"])
                if p:
                    vals = p["vals"] or []
                    if (0 < p["distinct_capped"] <= build_bird.MAX_VALUES and p["n"] >= 2 * len(vals)
                            and not any(len(v) > build_bird.MAX_VALUE_CHARS for v, _ in vals)):
                        col["values"] = [v for v, _ in vals]
                        rep["columns_with_values"] += 1
                cols.append(col)
            table = OrderedDict(name=pg)
            if t["quoted"] != pg:
                table["sql_name"] = t["quoted"]
            table.update(description="", original_name=orig, rows=t["rows"], columns=cols,
                         primary_key=t["primary_key"], unique=t["unique"], foreign_keys=t["foreign_keys"])
            tables.append(table)
            rep["tables"] += 1
            rep["columns"] += len(cols)
            rep["foreign_keys"] += len(t["foreign_keys"])
        with open(os.path.join(out_dir, db + ".json"), "w") as f:
            json.dump(OrderedDict(dialect="postgresql", db_id=db, notes=[], tables=tables), f, indent=1,
                      ensure_ascii=False)
            f.write("\n")
        report[db] = rep
    return report


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--split", required=True, help="a name: the question ids are <split>_<question_id>")
    ap.add_argument("--json", required=True, help="BIRD's train.json or dev.json")
    ap.add_argument("--tables", required=True, help="BIRD's train_tables.json or dev_tables.json")
    ap.add_argument("--sqlite-root", required=True, help="the split's *_databases directory")
    ap.add_argument("--prefix", required=True, help="PostgreSQL database name prefix used by convert_sqlite.py")
    ap.add_argument("--out", required=True, help="output directory, relative to the harness or absolute")
    ap.add_argument("--exclude-minidev", help="the MINIDEV directory: drop Mini-Dev's questions")
    ap.add_argument("--timeout-s", type=float, default=60)
    ap.add_argument("--jobs", type=int, default=8)
    ap.add_argument("--float-tolerance", type=float, default=1e-5)
    ap.add_argument("--only", choices=["schemas", "questions"])
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    env = pg_scratch.conn_env(a)
    harness = os.path.dirname(HERE)
    out = a.out if os.path.isabs(a.out) else os.path.join(harness, a.out)
    os.makedirs(out, exist_ok=True)
    rel_out = os.path.relpath(out, harness)
    with open(a.tables) as f:
        tables_json = json.load(f)
    report = OrderedDict()
    if a.only != "questions":
        report["schemas"] = build_schemas(env, a.prefix, tables_json, a.sqlite_root, os.path.join(out, "schemas"))
    if a.only != "schemas":
        with open(a.json) as f:
            src = json.load(f)
        for i, q in enumerate(src):         # train.json has no ids: its index, before any filtering
            q.setdefault("question_id", i)
        if a.exclude_minidev:
            with open(os.path.join(a.exclude_minidev, "mini_dev_sqlite.json")) as f:
                minidev = json.load(f)
            mini = {(q["db_id"], norm_text(q["question"])) for q in minidev}
            # Mini-Dev's question_id is the question's index in dev.json; a few Mini-Dev questions
            # were reworded, so match by either the text or the index.
            mini_idx = {q["question_id"] for q in minidev}
            before = len(src)
            src = [q for i, q in enumerate(src)
                   if (q["db_id"], norm_text(q["question"])) not in mini and i not in mini_idx]
            report["minidev_removed"] = before - len(src)

        def gold(q):
            return run_gold(os.path.join(a.sqlite_root, q["db_id"], q["db_id"] + ".sqlite"),
                            q["SQL"], a.timeout_s)
        with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:
            checks = list(pool.map(gold, src))
        kept, excluded = [], []
        seen = Counter()
        for q, c in zip(src, checks):
            text = q["question"].strip()
            if (q.get("evidence") or "").strip():
                text += "\nHint: " + q["evidence"].strip()
            rec = OrderedDict(id="%s_%s" % (a.split, q["question_id"]), set=q["db_id"], category=q["db_id"],
                              schema=os.path.join(rel_out, "schemas", q["db_id"] + ".json"),
                              dbname=a.prefix + q["db_id"].lower(), question=text, gold_sql_sqlite=q["SQL"],
                              ordered=False, compare="set")
            if q.get("difficulty"):
                rec["difficulty"] = q["difficulty"]
            if a.float_tolerance:
                rec["float_tolerance"] = a.float_tolerance
            seen[c["status"]] += 1
            if c["status"] == "ok":
                rec["gold_rows"] = c["gold_rows"]
                kept.append(rec)
            else:
                excluded.append(OrderedDict(rec, reason=c["status"], diagnostic=c.get("diagnostic", "")))
        for name, rows in (("questions.jsonl", kept), ("excluded.jsonl", excluded)):
            with open(os.path.join(out, name), "w") as f:
                for r in rows:
                    f.write(json.dumps(r, ensure_ascii=False) + "\n")
        report["questions"] = OrderedDict(total=len(src), kept=len(kept), by_status=dict(seen),
                                          kept_by_database=dict(Counter(q["category"] for q in kept)))
    with open(os.path.join(out, "report.json"), "w") as f:
        json.dump(report, f, indent=1, ensure_ascii=False)
    json.dump({k: v for k, v in report.items() if k != "schemas"}, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    main()
