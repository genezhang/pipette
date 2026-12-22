#!/usr/bin/env python3
"""Coverage questions: training questions that need the query patterns BIRD's train split rarely asks.

    eval "$(python3 bird/setup_bird.py env ROOT)"
    python3 bird/setup_bird.py reader ROOT      # once: the role the reference queries run as
    python3 train/gen_coverage.py --schemas bird/train/schemas --prefix bt_ --out bird/coverage \\
        [--per-call 12] [--calls 2] [--model claude-sonnet-5-5] [--only db1,db2] [--concurrency 6]

BIRD's training questions are mostly filter, join and count. The trained models also need
anti-joins, latest/top-N per group with ties, groups that must show 0, ranks and running totals,
"all of" questions, percentages with the right denominator, sums over two children without
double counting, null-aware comparisons and the like. For each training database the model is
shown the schema (no query language is named beyond SQL) and asked for questions that each need
one listed pattern, with a hint line in BIRD's style and a reference PostgreSQL query.

A question is kept only when its reference query runs on the database (as the read-only role, with
the statement timeout), returns 1 to 200 rows, and is not all NULL. The reference result becomes
the question's gold. The teacher then answers each question from scratch in both languages
(run_eval.py, arms sql_checks and pipette_conv); export_sft.py keeps a question only when an
answer matches the gold. So a training example needs two independent solutions, written in
different contexts, to agree: that filters most wrong reference queries and wrong answers.

Writes OUT/questions.jsonl (run_eval.py's format, with gold_rows) and OUT/report.json. The
questions are derived from BIRD's databases (CC BY-SA 4.0): never commit them.
"""
import argparse
import json
import os
import random
import re
import sys
import threading
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
HARNESS = os.path.dirname(HERE)
sys.path.insert(0, HARNESS)
import run_eval      # noqa: E402

PATTERNS = [
    ("anti_join", "entities with no related row of some kind (e.g. customers who never ordered)"),
    ("anti_join_null", "entities not matching a list that comes from a column that may contain NULL"),
    ("latest_per_group", "for each group, the most recent (or earliest) related row and one of its values"),
    ("top_n_per_group", "for each group, the top 2 or 3 rows by some value, saying what to do with ties"),
    ("top_n_ties", "the top N overall by a value where ties at the cut must all be included"),
    ("missing_groups_zero", "a count or sum for EVERY member of a dimension, 0 for those with no rows"),
    ("all_categories", "a figure for every value of a small listed set, including values with no rows"),
    ("fanout_two_children", "per entity, totals from two different child tables at once"),
    ("fanout_sum_after_join", "a sum of a parent's column across a join to a to-many child"),
    ("count_distinct", "how many distinct entities satisfy a condition reached through a to-many join"),
    ("percentage", "a percentage or ratio where the numerator and denominator are both counts"),
    ("weighted_average", "an average weighted by another column, or an average of per-group averages vs overall"),
    ("integer_division", "a ratio of two integer columns that must not be truncated"),
    ("rank", "the rank or position of rows within groups by some value"),
    ("running_total", "a running (cumulative) total or count in a stated order"),
    ("lag_difference", "the change of a value from the previous row in a stated order"),
    ("relational_division", "entities related to ALL members of some set"),
    ("both_conditions", "entities that have one related row meeting A and another meeting B"),
    ("self_comparison", "rows compared with other rows of the same table (e.g. above their group's average)"),
    ("null_comparison", "a filter where NULLs must be treated explicitly (unknown vs not equal)"),
    ("null_aggregate", "an aggregate where NULLs or empty groups change the answer (avg vs sum/count)"),
    ("outer_join_filter", "a left join where a condition on the right side must not drop unmatched left rows"),
    ("having", "groups filtered by an aggregate condition"),
    ("date_bucket", "counts or sums per month or year, in a stated period"),
    ("date_boundary", "a period filter where the end date's whole day must be included"),
    ("case_bucket", "rows bucketed into labelled ranges with CASE, then counted"),
    ("second_highest", "the second-highest (or N-th) distinct value of something"),
    ("exists_in_group", "groups where at least one / none of the members meets a condition"),
]

PROMPT = """You write realistic questions that an analyst could ask about this PostgreSQL database, each with \
a correct reference query.

{schema}

Write {n} questions. Each must need the query pattern named for it (use each pattern at most once):
{patterns}

Rules:
- Ask in plain business language, as a user would, without naming SQL constructs. Put any \
definition the question relies on (which column means what, what a value code means) in a hint, \
in this style: "Hint: <phrase> refers to <column/condition>; ...".
- The answer must be unambiguous from the question and hint: say how to break ties, what to \
show for groups with no rows, whether to round and to how many places, and which columns to return.
- Return few columns (1-3) and at most 50 rows: add a filter or a top-N when a full listing \
would be long.
- Use only tables and columns that exist above, and values that the columns' listed values or \
names make plausible.
- The reference query is one PostgreSQL SELECT that answers exactly the question.

Reply with one JSON object per line and nothing else:
{{"pattern": "<pattern name>", "question": "<question>", "hint": "<hint, or empty>", "sql": "<query>"}}"""


def parse(text):
    out = []
    for line in text.splitlines():
        line = line.strip().strip(",")
        if not line.startswith("{"):
            continue
        try:
            d = json.loads(line)
        except ValueError:
            continue
        if isinstance(d, dict) and d.get("question") and d.get("sql"):
            out.append(d)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--schemas", required=True, help="directory of build_split.py schema files")
    ap.add_argument("--prefix", required=True, help="PostgreSQL database name prefix (bt_)")
    ap.add_argument("--out", required=True)
    ap.add_argument("--per-call", type=int, default=12)
    ap.add_argument("--calls", type=int, default=2, help="calls per database, each with a different pattern draw")
    ap.add_argument("--model", default="claude-sonnet-5-5")
    ap.add_argument("--only", default="")
    ap.add_argument("--concurrency", type=int, default=6)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--max-rows", type=int, default=200)
    a = ap.parse_args()

    out_dir = a.out if os.path.isabs(a.out) else os.path.join(HARNESS, a.out)
    os.makedirs(out_dir, exist_ok=True)
    backend = run_eval.ClaudeCliBackend(a.model)
    gold_cmd = ["python3", "executors/sql_psql.py"]
    base_env = dict(os.environ)
    # Model-written SQL never runs as the cluster owner, whom a read-only transaction does not hold.
    base_env["PGUSER"] = os.environ.get("PIPETTE_EVAL_DB_USER") or "pipette_reader"
    only = set(filter(None, a.only.split(",")))
    dbs = sorted(f[:-5] for f in os.listdir(a.schemas) if f.endswith(".json") and (not only or f[:-5] in only))
    if dbs:
        check = run_eval.run_executor(gold_cmd, "select 1", dict(base_env, PGDATABASE=a.prefix + dbs[0]))
        if check.get("status") != "ok":
            sys.exit("cannot query %s%s as %s: %s\n(create the role with: python3 bird/setup_bird.py reader ROOT)"
                     % (a.prefix, dbs[0], base_env["PGUSER"], check.get("diagnostic", "")[:300]))
    rnd = random.Random(a.seed)
    jobs = []
    for db in dbs:
        for c in range(a.calls):
            pats = rnd.sample(PATTERNS, min(a.per_call, len(PATTERNS)))
            jobs.append((db, c, pats))
    lock = threading.Lock()
    kept, report = [], {"calls": 0, "call_errors": 0, "proposed": 0, "kept": 0, "dropped": {}}

    def drop(why):
        with lock:
            report["dropped"][why] = report["dropped"].get(why, 0) + 1

    def work(job):
        db, c, pats = job
        spath = os.path.join(a.schemas, db + ".json")
        schema_text = run_eval.render_schema(json.load(open(spath)), "sql_ddl")
        prompt = PROMPT.format(schema=schema_text, n=len(pats),
                               patterns="\n".join("- %s: %s" % p for p in pats))
        try:
            r = backend.complete("You are an expert PostgreSQL analyst.", [{"role": "user", "content": prompt}], {})
        except run_eval.BackendError as e:
            with lock:
                report["call_errors"] += 1
            print("call failed", db, c, str(e)[:200], flush=True)
            return
        items = parse(r["text"])
        env = dict(base_env, PGDATABASE=a.prefix + db)
        with lock:
            report["calls"] += 1
            report["proposed"] += len(items)
        for k, d in enumerate(items):
            sql = d["sql"].strip().rstrip(";")
            res = run_eval.run_executor(gold_cmd, sql, env)
            if res.get("status") != "ok":
                drop("reference query failed")
                continue
            rows = res.get("rows") or []
            if not rows:
                drop("reference result empty")
                continue
            if len(rows) > a.max_rows:
                drop("reference result too long")
                continue
            if all(v is None for row in rows for v in row):
                drop("reference result all NULL")
                continue
            q = d["question"].strip()
            hint = re.sub(r"^(hint:\s*)+", "", (d.get("hint") or "").strip(), flags=re.I)
            if hint:
                q += "\nHint: " + hint
            rec = {"id": "cov_%s_%d_%d" % (db, c, k), "set": db, "category": d.get("pattern", "?"),
                   "schema": os.path.relpath(spath, HARNESS), "dbname": a.prefix + db, "question": q,
                   "gold_sql": sql, "ordered": False, "compare": "set", "float_tolerance": 1e-05,
                   "gold_rows": rows}
            with lock:
                kept.append(rec)
                report["kept"] += 1
        print("%s/%d: %d proposed" % (db, c, len(items)), flush=True)

    with ThreadPoolExecutor(a.concurrency) as pool:
        list(pool.map(work, jobs))
    kept.sort(key=lambda r: r["id"])
    with open(os.path.join(out_dir, "questions.jsonl"), "w") as f:
        for r in kept:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    by = {}
    for r in kept:
        by[r["category"]] = by.get(r["category"], 0) + 1
    report["kept_by_pattern"] = dict(sorted(by.items()))
    with open(os.path.join(out_dir, "report.json"), "w") as f:
        json.dump(report, f, indent=1)
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
