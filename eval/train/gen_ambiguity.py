#!/usr/bin/env python3
"""The ambiguity set: questions with two readings that give different answers, and clear controls.

    eval "$(python3 bird/setup_bird.py env ROOT)"
    python3 train/gen_ambiguity.py --schemas bird/train/schemas --prefix bt_ --out bird/ambiguity \\
        --backend openai-compat --model qwen4-35b --openai-base-url http://HOST:PORT/v1 \\
        [--per-call 6] [--calls 1] [--only db1,db2] [--concurrency 2]

docs/design/fork_and_save.md §5. For each training database a model that knows only SQL (it is not
told about Pipette or `readings`) is asked for questions an analyst might really ask that have two
reasonable readings, each reading with a reference PostgreSQL query, and for as many clear questions
with one reference query. Training databases only: never BIRD dev, Mini-Dev or LiveSQLBench.

An ambiguous question is kept only when both reference queries run (as the read-only role, with the
statement timeout), each returns 1 to 200 rows that are not all NULL (nor a lone 0), and the two answers DIFFER on
the data under the rule that scores them (sets of rows, numbers by value). A control is kept when its
query runs and returns 1 to 200 rows that are not all NULL (nor a lone 0). A second call to the same
model then checks each item: that every query computes what it says, and that both readings are
reasonable or the control has only one. It is the same model, so this is not an independent audit.
--no-audit skips it.

Each question is in run_eval.py's format. An ambiguous one carries `ambiguous: true`, `readings`
(a list of {"name", "meaning", "sql", "gold_rows"}, the more likely first) and `gold_rows` of the
first reading, so a single-answer run scores it as before; ambiguity_report.py scores coverage of
the readings. A control carries `ambiguous: false`.

Writes OUT/questions.jsonl and OUT/report.json. The questions are derived from BIRD's databases
(CC BY-SA 4.0): never commit them.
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
import scoring       # noqa: E402

KINDS = [
    ("entity_or_rows", "count or list the entities, or the related rows (customers vs their orders)"),
    ("include_missing", "whether rows with an unknown or missing value are included"),
    ("period", "which period: calendar year vs a rolling window, or which date column defines it"),
    ("boundary", "whether a limit is inclusive or exclusive ('over 100', 'up to 2010')"),
    ("ties_at_top", "the top N when several rows tie at the cut: include all tied rows or exactly N"),
    ("average_level", "an average per entity vs per row (mean of means vs overall mean)"),
    ("latest_meaning", "'latest' or 'first' by different date or id columns"),
    ("denominator", "a percentage of all rows vs of the rows where the value is known"),
    ("status_scope", "whether cancelled, inactive or otherwise flagged rows count"),
    ("distinct_or_total", "a count of distinct values vs of all occurrences"),
    ("which_amount", "which of two amount-like columns (gross vs net, list vs paid) is meant"),
    ("any_or_all", "entities where any related row meets a condition vs where all of them do"),
]

PROMPT = """You write realistic questions that a business user might ask an analyst about this PostgreSQL \
database.

{schema}

Part 1. Write {n} AMBIGUOUS questions: questions a real user would plausibly ask, that have two \
reasonable readings which can give different answers on this data. Use these kinds of ambiguity, one \
question each:
{kinds}
For each, write the question as the user would (do not hint at the ambiguity, and do not resolve it), \
then the two readings: a short name, one sentence saying what that reading means, and one PostgreSQL \
SELECT that answers the question under that reading. Put the reading you think more likely first. \
Both readings must return the same columns (same names, same order).

Part 2. Write {n} CLEAR questions about the same database: each has exactly one reasonable reading, \
so state whatever would otherwise be ambiguous (ties, periods, inclusive bounds, which column, whether \
missing values count). Give one PostgreSQL SELECT for each.

Rules for both parts:
- Ask in plain business language, without naming SQL constructs or column names in code form.
- Prefer answers that are a number, a few numbers per group, or a short COMPLETE list (at most 30 rows) that needs no LIMIT. Use LIMIT only when the question itself asks for a top N, and then order by the value and a unique key, so that the cut is well defined.
- Each query must compute exactly what its reading (or the clear question) says. Count each entity once: a join to a table with several rows per entity repeats it, so use EXISTS, COUNT(DISTINCT ...) or aggregate before joining, unless the reading is about the related rows themselves.
- Return 1 to 3 columns.
- Use only tables and columns that exist above, and values that appear in the columns' listed values (spelled exactly as listed).

Reply with one JSON object per line and nothing else, in this form:
{{"kind": "<ambiguity kind>", "question": "<question>", "readings": [{{"name": "<short_name>", "meaning": "<one sentence>", "sql": "<query>"}}, {{"name": "<short_name>", "meaning": "<one sentence>", "sql": "<query>"}}]}}
{{"kind": "clear", "question": "<question>", "sql": "<query>"}}"""


AUDIT = """Check one question written for this PostgreSQL database.

{schema}

{item}

Answer three things, strictly:
1. faithful: does each query compute exactly what its stated meaning (or the question) says, on this schema? A query that repeats rows through a join, filters on a wrong value, or answers something else is not faithful.
2. {kind_check}
3. reason: one sentence.

Reply with one JSON object and nothing else:
{{"faithful": true|false, "{kind_key}": true|false, "reason": "<sentence>"}}"""


def audit(backend, schema_text, rec):
    """A second call that checks the item; returns (ok, verdict)."""
    if rec["ambiguous"]:
        item = "Question: %s\n" % rec["question"] + "\n".join(
            "Reading '%s': %s\nQuery: %s\nFirst rows: %s" % (
                r["name"], r["meaning"], r["sql"], json.dumps(r["gold_rows"][:5])) for r in rec["readings"])
        kind_key = "ambiguous"
        kind_check = ("ambiguous: would a careful analyst, reading the question as a business user wrote "
                      "it, find BOTH readings reasonable (neither far-fetched)?")
    else:
        item = "Question: %s\nQuery: %s\nFirst rows: %s" % (
            rec["question"], rec["gold_sql"], json.dumps(rec["gold_rows"][:5]))
        kind_key = "clear"
        kind_check = ("clear: does the question have only one reasonable reading, with nothing left to "
                      "guess (no hidden code meanings, unstated periods, ties or bounds)?")
    prompt = AUDIT.format(schema=schema_text, item=item, kind_check=kind_check, kind_key=kind_key)
    try:
        r = backend.complete("You are a strict reviewer of analytics questions.",
                             [{"role": "user", "content": prompt}], {})
    except run_eval.BackendError as e:
        return False, {"error": str(e)[:200]}
    for line in reversed(r["text"].strip().splitlines()):
        line = line.strip()
        if line.startswith("{"):
            try:
                v = json.loads(line)
            except ValueError:
                continue
            return bool(v.get("faithful")) and bool(v.get(kind_key)), v
    m = re.search(r"\{.*\}", r["text"], re.S)
    if m:
        try:
            v = json.loads(m.group(0))
            return bool(v.get("faithful")) and bool(v.get(kind_key)), v
        except ValueError:
            pass
    return False, {"error": "no verdict"}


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
        if not isinstance(d, dict) or not d.get("question"):
            continue
        if d.get("kind") == "clear" and d.get("sql"):
            out.append(d)
        elif isinstance(d.get("readings"), list) and len(d["readings"]) == 2 and all(
                isinstance(r, dict) and r.get("sql") and r.get("name") for r in d["readings"]):
            out.append(d)
    return out


def name_of(s, used):
    s = re.sub(r"[^a-z0-9_]", "_", str(s).lower()).strip("_") or "reading"
    if s[0].isdigit():
        s = "r_" + s
    while s in used:
        s += "_2"
    used.add(s)
    return s


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--schemas", required=True, help="directory of build_split.py schema files (training split)")
    ap.add_argument("--prefix", required=True, help="PostgreSQL database name prefix, e.g. bt_")
    ap.add_argument("--out", required=True)
    ap.add_argument("--per-call", type=int, default=6, help="ambiguous questions per call (and as many clear ones)")
    ap.add_argument("--calls", type=int, default=1, help="calls per database, each with other kinds")
    ap.add_argument("--backend", choices=["claude-cli", "openai-compat"], default="openai-compat")
    ap.add_argument("--model", default="qwen4-35b")
    ap.add_argument("--openai-base-url")
    ap.add_argument("--max-tokens", type=int, default=16000)
    ap.add_argument("--extra-body", default="", help="JSON merged into each openai-compat request")
    ap.add_argument("--only", default="")
    ap.add_argument("--concurrency", type=int, default=2)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--max-rows", type=int, default=200)
    ap.add_argument("--no-audit", action="store_true", help="skip the second call that checks each item")
    a = ap.parse_args()

    out_dir = a.out if os.path.isabs(a.out) else os.path.join(HARNESS, a.out)
    os.makedirs(out_dir, exist_ok=True)
    if a.backend == "claude-cli":
        backend = run_eval.ClaudeCliBackend(a.model)
    else:
        backend = run_eval.OpenAiCompatBackend(a.model, base_url=a.openai_base_url, max_tokens=a.max_tokens,
                                               temperature=0.7,
                                               extra_body=json.loads(a.extra_body) if a.extra_body else None)
    gold_cmd = ["python3", "executors/sql_psql.py"]
    base_env = dict(os.environ)
    if os.environ.get("PIPETTE_EVAL_DB_USER"):
        base_env["PGUSER"] = os.environ["PIPETTE_EVAL_DB_USER"]
    only = set(filter(None, a.only.split(",")))
    dbs = sorted(f[:-5] for f in os.listdir(a.schemas) if f.endswith(".json") and (not only or f[:-5] in only))
    rnd = random.Random(a.seed)
    jobs = []
    for db in dbs:
        for c in range(a.calls):
            jobs.append((db, c, rnd.sample(KINDS, min(a.per_call, len(KINDS)))))
    lock = threading.Lock()
    kept = []
    report = {"model": a.model, "calls": 0, "call_errors": 0, "proposed_ambiguous": 0, "proposed_clear": 0,
              "kept_ambiguous": 0, "kept_clear": 0, "dropped": {}}

    def drop(why):
        with lock:
            report["dropped"][why] = report["dropped"].get(why, 0) + 1

    def answer(sql, env):
        res = run_eval.run_executor(gold_cmd, sql.strip().rstrip(";"), env)
        if res.get("status") != "ok":
            return None, "query failed"
        rows = res.get("rows") or []
        if not rows:
            return None, "result empty"
        if len(rows) > a.max_rows:
            return None, "result too long"
        if all(v is None for row in rows for v in row):
            return None, "result all NULL"
        if len(rows) == 1 and len(rows[0]) == 1 and str(rows[0][0]).strip() in ("0", "0.0", "0.00"):
            # A lone zero in a generated question usually means a guessed value or period the
            # data does not have, not a real answer.
            return None, "result a single 0"
        return rows, None

    def work(job):
        db, c, kinds = job
        spath = os.path.join(a.schemas, db + ".json")
        schema_text = run_eval.render_schema(json.load(open(spath)), "sql_ddl")
        prompt = PROMPT.format(schema=schema_text, n=len(kinds), kinds="\n".join("- %s: %s" % k for k in kinds))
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
        base = {"set": db, "schema": os.path.relpath(spath, HARNESS), "dbname": a.prefix + db,
                "ordered": False, "compare": "set", "float_tolerance": 1e-05}
        n_amb = n_clear = 0
        for k, d in enumerate(items):
            q = d["question"].strip()
            if d.get("kind") == "clear":
                n_clear += 1
                rows, why = answer(d["sql"], env)
                if why:
                    drop("clear: " + why)
                    continue
                rec = dict(base, id="amb_%s_%d_c%d" % (db, c, k), category="clear", question=q,
                           ambiguous=False, gold_sql=d["sql"].strip().rstrip(";"), gold_rows=rows)
            else:
                n_amb += 1
                readings, used, bad = [], set(), None
                for rd in d["readings"]:
                    rows, why = answer(rd["sql"], env)
                    if why:
                        bad = "ambiguous: a reading's " + why
                        break
                    readings.append({"name": name_of(rd["name"], used), "meaning": str(rd.get("meaning", "")),
                                     "sql": rd["sql"].strip().rstrip(";"), "gold_rows": rows})
                if bad:
                    drop(bad)
                    continue
                # The rule run_eval.py scores with: readings that differ only in repeated rows
                # would both match either answer.
                same, _ = scoring.compare(readings[0]["gold_rows"], readings[1]["gold_rows"], base["ordered"],
                                          as_set=base["compare"] == "set",
                                          float_tolerance=base["float_tolerance"])
                if same:
                    drop("ambiguous: the readings agree on this data")
                    continue
                rec = dict(base, id="amb_%s_%d_a%d" % (db, c, k), category=str(d.get("kind", "?")), question=q,
                           ambiguous=True, readings=readings, gold_sql=readings[0]["sql"],
                           gold_rows=readings[0]["gold_rows"])
            if not a.no_audit:
                ok, verdict = audit(backend, schema_text, rec)
                rec["audit"] = verdict
                if not ok:
                    drop(("ambiguous" if rec["ambiguous"] else "clear") + ": failed the audit")
                    with lock:
                        report.setdefault("audit_failed", []).append({"id": rec["id"], **verdict})
                    continue
            with lock:
                kept.append(rec)
                report["kept_ambiguous" if rec["ambiguous"] else "kept_clear"] += 1
        with lock:
            report["proposed_ambiguous"] += n_amb
            report["proposed_clear"] += n_clear
        print("%s/%d: %d ambiguous, %d clear proposed" % (db, c, n_amb, n_clear), flush=True)

    with ThreadPoolExecutor(a.concurrency) as pool:
        list(pool.map(work, jobs))
    kept.sort(key=lambda r: r["id"])
    with open(os.path.join(out_dir, "questions.jsonl"), "w") as f:
        for r in kept:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    by = {}
    for r in kept:
        by[r["category"]] = by.get(r["category"], 0) + 1
    report["kept_by_kind"] = dict(sorted(by.items()))
    with open(os.path.join(out_dir, "report.json"), "w") as f:
        json.dump(report, f, indent=1)
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
