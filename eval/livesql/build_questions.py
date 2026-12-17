#!/usr/bin/env python3
"""Question set and schema files for LiveSQLBench-Base-Full v1 (SELECT tasks only).

    eval "$(python3 bird/setup_bird.py env ROOT)"
    python3 -I livesql/build_questions.py --data livesqlbench_data.jsonl --gt GT.jsonl \\
        --meta META_DIR --prefix ls_ --out livesql/data [--timeout-s 60]

Inputs: the public task file, the ground-truth file the benchmark sends by email (sol_sql,
external_knowledge, test_cases), and META_DIR/<db>/ with <db>_column_meaning_base.json and
<db>_kb.jsonl from the public dataset. The databases are loaded by livesql/load.py.

Only the 'Query' tasks are used (the 'Management' ones change the database). A task whose
preprocess_sql is not empty is skipped. Each question carries:
- the task's `query` text;
- a hint with the knowledge-base entries its ground truth uses (external_knowledge, plus their
  children, recursively), as name, description and definition. This is the oracle-knowledge
  setting, like BIRD's evidence line; the benchmark's harder setting, where the model must find
  the entries itself, is not reproduced.
- gold rows from running the ground-truth SQL here as the read-only role (no task's gold comes
  from the benchmark's own result files); `ordered` from the task's conditions.order.

Schema files are build_split.py's format, with the column meanings as descriptions. Everything
written is CC BY-SA 4.0 data, and the ground truth must not leak: never commit OUT.
"""
import argparse
import json
import os
import sys
from collections import OrderedDict

HERE = os.path.dirname(os.path.abspath(__file__))
HARNESS = os.path.dirname(HERE)
sys.path.insert(0, HARNESS)
sys.path.insert(0, os.path.join(HARNESS, "bird"))
import build_bird   # noqa: E402
import run_eval     # noqa: E402


def describe(v):
    if isinstance(v, str):
        return v
    if isinstance(v, dict):
        # a JSON column: its overall meaning and its fields
        parts = []
        for k, x in v.items():
            parts.append("%s: %s" % (k, describe(x)))
        return "; ".join(parts)
    return json.dumps(v, ensure_ascii=False)


def build_schema(env, db, meta_dir, out_dir):
    cat = build_bird.read_catalog(env)
    meanings = json.load(open(os.path.join(meta_dir, db, db + "_column_meaning_base.json")))
    desc = {}
    for k, v in meanings.items():
        parts = k.split("|")
        if len(parts) == 3:
            desc[(parts[1].lower(), parts[2].lower())] = describe(v)
    tables, n_desc, n_cols = [], 0, 0
    for name in sorted(cat):
        t = cat[name]
        prof = build_bird.profile_text_columns(env, t)
        cols = []
        for c in t["columns"]:
            col = OrderedDict(name=c["name"])
            if c["quoted"] != c["name"]:
                col["sql_name"] = c["quoted"]
            col["type"] = c["type"]
            col["nullable"] = c["nullable"]
            d = desc.get((name.lower(), c["name"].lower()))
            if d:
                col["description"] = d
                n_desc += 1
            p = prof.get(c["name"])
            if p:
                vals = p["vals"] or []
                if (0 < p["distinct_capped"] <= build_bird.MAX_VALUES and p["n"] >= 2 * len(vals)
                        and not any(len(v) > build_bird.MAX_VALUE_CHARS for v, _ in vals)):
                    col["values"] = [v for v, _ in vals]
            cols.append(col)
            n_cols += 1
        table = OrderedDict(name=name)
        if t["quoted"] != name:
            table["sql_name"] = t["quoted"]
        table.update(description="", rows=t["rows"], columns=cols, primary_key=t["primary_key"],
                     unique=t["unique"], foreign_keys=t["foreign_keys"])
        tables.append(table)
    path = os.path.join(out_dir, "schemas", db + ".json")
    with open(path, "w") as f:
        json.dump(OrderedDict(dialect="postgresql", db_id=db, notes=[], tables=tables), f, indent=1,
                  ensure_ascii=False)
        f.write("\n")
    return path, {"tables": len(tables), "columns": n_cols, "described": n_desc}


def knowledge(kb, ids):
    """The entries ids name, then their children, in id order, each once."""
    seen, todo = set(), list(ids)
    while todo:
        i = todo.pop()
        if i in seen or i not in kb:
            continue
        seen.add(i)
        ch = kb[i].get("children_knowledge")
        if isinstance(ch, list):
            todo.extend(ch)
    out = []
    for i in sorted(seen):
        e = kb[i]
        line = "%s: %s" % (e.get("knowledge", ""), e.get("description", ""))
        if e.get("definition"):
            line += " Definition: %s" % e["definition"]
        out.append(line)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--data", required=True)
    ap.add_argument("--gt", required=True)
    ap.add_argument("--meta", required=True)
    ap.add_argument("--prefix", default="ls_")
    ap.add_argument("--out", required=True)
    ap.add_argument("--timeout-s", type=int, default=60)
    ap.add_argument("--max-rows", type=int, default=20000)
    a = ap.parse_args()
    out = a.out if os.path.isabs(a.out) else os.path.join(HARNESS, a.out)
    os.makedirs(os.path.join(out, "schemas"), exist_ok=True)
    tasks = [json.loads(l) for l in open(a.data) if l.strip()]
    gt = {json.loads(l)["instance_id"]: json.loads(l) for l in open(a.gt) if l.strip()}
    env0 = dict(os.environ)
    if os.environ.get("PIPETTE_EVAL_DB_USER"):
        env0["PGUSER"] = os.environ["PIPETTE_EVAL_DB_USER"]
    env0["PIPETTE_EVAL_STATEMENT_TIMEOUT_MS"] = str(a.timeout_s * 1000)
    schemas, kbs, report = {}, {}, OrderedDict(schemas={}, status={})
    kept = []
    for t in tasks:
        iid, db = t["instance_id"], t["selected_database"]

        def status(s):
            report["status"][s] = report["status"].get(s, 0) + 1

        if t.get("category") != "Query":
            status("not a query task")
            continue
        g = gt.get(iid)
        if not g or not g.get("sol_sql"):
            status("no ground truth")
            continue
        if t.get("preprocess_sql"):
            status("needs preprocess_sql")
            continue
        sols = [s for s in g["sol_sql"] if s.strip()]
        if len(sols) != 1:
            status("ground truth is not one statement")
            continue
        env = dict(env0, PGDATABASE=a.prefix + db)
        if db not in schemas:
            # the schema is read as the loading superuser's environment, not the reader's
            senv = dict(os.environ, PGDATABASE=a.prefix + db)
            schemas[db], report["schemas"][db] = build_schema(senv, db, a.meta, out)
            kbs[db] = {e["id"]: e for e in map(json.loads, open(os.path.join(a.meta, db, db + "_kb.jsonl")))}
        res = run_eval.run_executor(["python3", "executors/sql_psql.py"], sols[0].strip().rstrip(";"), env,
                                    timeout=a.timeout_s + 30)
        if res.get("status") != "ok":
            status("ground truth failed here")
            continue
        rows = res.get("rows") or []
        if len(rows) > a.max_rows:
            status("too many rows")
            continue
        status("ok" if rows else "ok, empty result")
        q = t["query"].strip()
        hint = knowledge(kbs[db], g.get("external_knowledge") or [])
        if hint:
            q += "\nHint: " + " | ".join(hint)
        cond = t.get("conditions") or {}
        rec = OrderedDict(id="ls_" + iid, set=db, category=db,
                          schema=os.path.relpath(schemas[db], HARNESS), dbname=a.prefix + db, question=q,
                          ordered=bool(cond.get("order")), float_tolerance=1e-05, gold_rows=rows)
        if not cond.get("order"):
            rec["compare"] = "set"
        kept.append(rec)
    with open(os.path.join(out, "questions.jsonl"), "w") as f:
        for r in kept:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    report["kept"] = len(kept)
    with open(os.path.join(out, "report.json"), "w") as f:
        json.dump(report, f, indent=1)
    print(json.dumps({"kept": len(kept), "status": report["status"]}, indent=1))


if __name__ == "__main__":
    main()
