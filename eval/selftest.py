#!/usr/bin/env python3
"""Offline self-tests for the harness. No model is called and nothing leaves the machine.

    python3 selftest.py --scratch DIR          # throwaway PostgreSQL in DIR
    python3 selftest.py --host H --port P --dbname D --load

Tests:
  generated files   fixture/* and questions/*.jsonl match what their generators produce
  scoring           the comparison rules (order, column permutation, numbers, NULL, duplicates)
  executor          one statement only, no psql meta-commands, read-only, timeout, error text, NULL vs ''
  per-question      a question's `schema` reaches the prompt and the executor (PIPETTE_EVAL_SCHEMA);
                    `"compare": "set"`; --categories and --sample
  dry-run gold      every question, every arm: 100% correct_first_try
  dry-run wrong     every trap: 0% correct (all wrong_silent)
  repair loop       an error is fed back; fixed on turn 2 -> correct_after_repair; never fixed -> failed
  resume            a second run with --resume executes nothing new
  claude-cli        argument plumbing and JSON parsing against a fake `claude` script
  anthropic-api     request shape and usage parsing against a local stub HTTP server
"""
import argparse
import http.server
import json
import os
import shutil
import stat
import sys
import tempfile
import threading
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "executors"))
sys.path.insert(0, os.path.join(HERE, "fixture"))
sys.path.insert(0, os.path.join(HERE, "questions"))
import pg_scratch            # noqa: E402
import run_eval              # noqa: E402
import scoring               # noqa: E402
import sql_psql              # noqa: E402

RESULTS = []


def test(name):
    def deco(fn):
        def run(*a):
            try:
                fn(*a)
                RESULTS.append((name, True, ""))
            except Exception as e:      # noqa: BLE001 - a self-test reports every failure
                RESULTS.append((name, False, "%s: %s" % (type(e).__name__, e)))
                if os.environ.get("SELFTEST_TRACE"):
                    traceback.print_exc()
        run.__name__ = fn.__name__
        return run
    return deco


def read(*parts):
    with open(os.path.join(HERE, *parts)) as f:
        return f.read()


@test("generated files are up to date")
def t_generated(env, tmp):
    import build_fixture
    import build
    files, _ = build_fixture.render()
    for name, text in files.items():
        assert read("fixture", name) == text, "fixture/%s differs from build_fixture.py output" % name
    for name in ("traps", "ordinary"):
        assert read("questions", name + ".jsonl") == build.render(name), "questions/%s.jsonl is stale" % name


@test("scoring rules")
def t_scoring(env, tmp):
    c = scoring.compare
    assert c([["1", "a"], ["2", "b"]], [["2", "b"], ["1", "a"]], False)[0]          # row order free
    assert not c([["1", "a"], ["2", "b"]], [["2", "b"], ["1", "a"]], True)[0]       # unless ordered
    assert c([["1", "a"], ["2", "b"]], [["a", "1"], ["b", "2"]], True)[0]           # column order free
    assert not c([["1", "a"], ["2", "b"]], [["a", "2"], ["b", "1"]], False)[0]      # but rows must line up
    assert c([["1.50"]], [["1.5000001"]], False)[0]                                 # numeric tolerance
    assert not c([["1.50"]], [["1.51"]], False)[0]
    assert c([["3"]], [["3.0"]], False)[0]
    assert not c([[None]], [["0"]], False)[0] and not c([[None]], [[""]], False)[0]  # NULL is only NULL
    assert c([[None]], [[None]], False)[0]
    assert not c([["a"], ["a"]], [["a"]], False)[0]                                 # duplicates count
    assert not c([["a"], ["a"], ["b"]], [["a"], ["b"], ["b"]], False)[0]
    assert not c([["1"]], [["1", "x"]], False)[0]                                   # extra column
    assert c([["2024-03-01"]], [["2024-03-01 00:00:00"]], False)[0]                 # date vs midnight
    assert c([["2010-07-19 14:01:36.0"]], [["2010-07-19 14:01:36+00"]], False)[0]   # SQLite vs PostgreSQL
    assert not c([["2010-07-19 14:01:36"]], [["2010-07-19 14:01:36+08"]], False)[0]  # another offset differs
    assert not c([["2010-07-19 14:01:36.5"]], [["2010-07-19 14:01:36"]], False)[0]  # fractions count
    assert c([["t"]], [["true"]], False)[0]
    assert c([], [], False)[0] and not c([], [["1"]], False)[0]
    assert c([["1", "1", "2"]], [["2", "1", "1"]], False)[0]                        # repeated values
    # "compare": "set": duplicates and row counts do not matter, the distinct rows do
    assert c([["a", "1"], ["a", "1"], ["b", "2"]], [["2", "b"], ["1", "a"]], False, as_set=True)[0]
    assert not c([["a"], ["b"]], [["a"], ["a"]], False, as_set=True)[0]
    assert not c([["a", "1"]], [["a"]], False, as_set=True)[0]
    assert c([], [], False, as_set=True)[0] and not c([["a"]], [], False, as_set=True)[0]
    # float_tolerance: relative, never between two numbers printed as integers
    assert c([["0.30000000000000004"]], [["0.3"]], False)[0]                        # 6 decimals is enough here
    assert not c([["402524570.0228404"]], [["402524570.42"]], False)[0]             # but not for a float4 sum
    assert c([["402524570.0228404"]], [["402524570.42"]], False, float_tolerance=1e-5)[0]
    assert c([["402524570"]], [["402524570.42"]], False, float_tolerance=1e-5)[0]
    assert not c([["402524570"]], [["402524571"]], False, float_tolerance=1e-5)[0]
    assert not c([["2.5"]], [["3"]], False, float_tolerance=1e-5)[0]
    assert c([["40.000009"], ["40.0000015"], ["7"]], [["40.000002"], ["7.0"]], False, as_set=True,
             float_tolerance=1e-5)[0]                                               # gold's near-duplicates merge
    assert c([[None, "x", "1.5"]], [["1.5000001", None, "x"]], False, float_tolerance=1e-5)[0]


@test("ambiguity set: coverage of the intended readings")
def t_ambiguity(env, tmp):
    import types
    import ambiguity_report
    q = {"id": "a", "question": "?", "category": "ties", "ordered": False, "compare": "set", "ambiguous": True,
         "gold_rows": [["1"]], "readings": [{"name": "exactly", "gold_rows": [["1"]]},
                                            {"name": "with_ties", "gold_rows": [["1"], ["2"]]}]}
    arm = types.SimpleNamespace(name="x", empty_feedback=False, repair="{{DIAGNOSTIC}}", executor=None)
    backend = types.SimpleNamespace(name="stub", complete=lambda *a: {"text": "q"})
    real = run_eval.run_executor

    def ask(question, verdict, rows_by):
        """One question answered with these readings (the first is the answer), as recorded."""
        first = next(iter(rows_by.values()))
        res = {"status": "ok", "columns": ["n"], "rows": first}
        if verdict:
            res["readings"] = {"verdict": verdict, "rows": rows_by}
        run_eval.run_executor = lambda *a: res
        try:
            return run_eval.run_question(question, "s", arm, "", backend, question["gold_rows"], {}, 1)
        finally:
            run_eval.run_executor = real
    both = ask(q, "differ", {"r": [["1"]], "s": [["2"], ["1"]]})
    assert both["turns"][-1]["readings"] == {"verdict": "differ", "covered": ["exactly", "with_ties"]}, both
    one = ask(q, "differ", {"r": [["1"]], "s": [["3"]]})
    assert one["turns"][-1]["readings"]["covered"] == ["exactly"], one
    single = ask(q, None, {"r": [["1"]]})
    assert "readings" not in single["turns"][-1] and single["outcome"] == "correct_first_try", single
    control = {**q, "id": "c", "ambiguous": False}
    del control["readings"]
    flagged = ask(control, "differ", {"r": [["1"]], "s": [["2"]]})
    assert "covered" not in flagged["turns"][-1]["readings"], flagged
    for rec, want in ((both, (1, 1)), (one, (0, 1)), (single, (0, 1))):
        r = ambiguity_report.report([q], [rec])
        assert r["covered"] == want, (rec, r)
    # one answer within the tolerance of both readings covers one of them; two answers cover both
    near = {**q, "float_tolerance": 1e-5, "gold_rows": [["250000"]],
            "readings": [{"name": "x", "gold_rows": [["250000"]]}, {"name": "y", "gold_rows": [["250001"]]}]}
    for rows_by, want in (({"r": [["250000.0"]], "s": [["7"]]}, ["x"]),
                          ({"r": [["250000.0"]], "s": [["250000"]]}, ["x", "y"])):
        got = ask(near, "differ", rows_by)["turns"][-1]["readings"]["covered"]
        assert got == want, (rows_by, got)
    down = {"id": "a", "arm": "x", "outcome": "harness_error", "turns": []}
    r = ambiguity_report.report([q], [down])
    assert r["ambiguous"] == 0 and r["harness_errors"] == 1, r
    r = ambiguity_report.report([q, control], [one, flagged])
    assert r["flagged"] == (1, 1) and r["false_flags"] == (1, 1), r


@test("ambiguity generator: malformed items, rounding, ties")
def t_gen_ambiguity(env, tmp):
    sys.path.insert(0, os.path.join(HERE, "train"))
    import gen_ambiguity as g
    two = [{"name": "a", "sql": "select 1"}, {"name": "b", "sql": "select 2"}]
    good = [{"kind": "clear", "question": "q", "sql": "select 1"}, {"kind": "period", "question": "q", "readings": two}]
    bad = [{"kind": "clear", "question": "q", "readings": two}, {"kind": "clear", "question": ["q"], "sql": "s"},
           {"kind": "clear", "question": "q", "sql": ["s"]}, {"kind": "period", "question": "q", "readings": two[:1]},
           {"kind": "period", "question": "q", "readings": [{"name": "a", "sql": 1}, two[1]]}, ["x"],
           {"kind": "clear", "question": "q \ud83d", "sql": "select 1"}]
    text = "```\n" + "\n".join(json.dumps(x) for x in good + bad) + '\n{"kind": "clear", "quest\n```\nDone.'
    items, malformed = g.parse(text)
    assert items == good and malformed == len(bad) + 1, (items, malformed)
    assert g.rounds_unasked("What share were late?", "select round(avg(x), 2) from t")
    assert not g.rounds_unasked("What share were late, to 2 decimals?", "select round(avg(x), 2) from t")
    assert not g.rounds_unasked("How many rounds?", "select count(*) from ground")
    assert g.rounds_unasked("What was the average in the first round?", "select round(avg(x), 1) from t")
    assert g.rounds_unasked("What is the average?", "select avg(x)::numeric(10, 2) from t")
    assert not g.rounds_unasked("What is the average, rounded to the nearest euro?", "select round(avg(x)) from t")
    exact = {"sql": "select x from t order by n desc, x limit 2", "gold_rows": [["a"], ["b"]]}
    tied = {"sql": "select x from t where n >= (select n from t order by n desc offset 1 limit 1)",
            "gold_rows": [["a"], ["b"], ["c"]]}
    assert g.tie_readings_ok([exact, tied]) and g.tie_readings_ok([tied, exact])
    assert not g.tie_readings_ok([exact, {**tied, "gold_rows": [["b"]]}])           # only the rows at the cut
    assert not g.tie_readings_ok([exact, {**tied, "sql": "select dense_rank() over (order by n) from t"}])
    assert not g.tie_readings_ok([exact, exact])

    def verdict(reply):
        class B:
            def complete(self, *a):
                if reply is None:
                    raise run_eval.BackendError("down")
                return {"text": reply}
        return g.audit(B(), "", {"ambiguous": False, "question": "q", "gold_sql": "s", "gold_rows": [["1"]]})
    assert verdict('{"faithful": true, "clear": true, "reason": ""}')[0]
    assert not verdict('{"faithful": "false", "clear": true, "reason": ""}')[0]
    assert "error" in verdict(None)[1] and "error" in verdict("no idea")[1]


@test("executor: guards, errors, NULL")
def t_executor(env, tmp):
    r = sql_psql.run("select 1 as a, null as b, '' as c, 'x;y' as d;", env)
    assert r == {"status": "ok", "columns": ["a", "b", "c", "d"], "rows": [["1", None, "", "x;y"]],
                 "notes": []}, r
    r = sql_psql.run("select 1 -- trailing; comment\n", env)
    assert r["status"] == "ok", r
    assert sql_psql.run("select 1; select 2", env)["status"] == "error"
    assert sql_psql.run("select 1 \\gexec", env)["status"] == "error"
    assert sql_psql.run("", env)["status"] == "error"
    r = sql_psql.run("select nope from customers", env)
    assert r["status"] == "error" and 'column "nope" does not exist' in r["diagnostic"], r
    r = sql_psql.run("delete from payments", env)
    assert r["status"] == "error" and "read-only" in r["diagnostic"], r
    r = sql_psql.run("commit; delete from payments", env)
    assert r["status"] == "error", r
    r = sql_psql.run("select pg_sleep(5)", env, timeout_ms=300)
    assert r["status"] == "error" and "statement timeout" in r["diagnostic"], r
    r = sql_psql.run("select count(*) from payments", env)
    assert r["status"] == "ok" and int(r["rows"][0][0]) > 0
    assert sql_psql.run("select 1 where false", env)["rows"] == []
    r = sql_psql.run("select * from (values ('', 1), ('a', 2), (null, 3)) v(x, n) order by n", env)
    assert [row[0] for row in r["rows"]] == ["", "a", None], r                      # '' alone on its line
    r = sql_psql.run("select x from (values ('', 1), ('a', 2), (null, 3)) v(x, n) order by n", env)
    assert r["rows"] == [[""], ["a"], [None]], r


@test("per-question schema, set comparison, --categories, --sample")
def t_schema_per_question(env_args, tmp):
    d = os.path.join(tmp, "perq")
    os.makedirs(d)
    with open(os.path.join(HERE, "fixture", "schema.json")) as f:
        full = json.load(f)
    paths = {}
    for name in ("regions", "products"):          # two one-table schemas
        paths[name] = os.path.join(d, name + ".json")
        with open(paths[name], "w") as f:
            json.dump(dict(full, tables=[t for t in full["tables"] if t["name"] == name]), f)
    # an executor that answers with the schema file it was told about, twice
    ex = os.path.join(d, "echo_schema.py")
    with open(ex, "w") as f:
        f.write("import json, os, sys\nsys.stdin.read()\np = os.environ.get('PIPETTE_EVAL_SCHEMA')\n"
                "print(json.dumps({'status': 'ok', 'columns': ['p'], 'rows': [[p], [p]]}))\n")
    arm = os.path.join(d, "echo.json")
    with open(arm, "w") as f:
        json.dump({"name": "echo", "system_prompt": "prompts/sql_raw.md", "schema_render": "outline",
                   "executor": [sys.executable, ex]}, f)
    qs = []
    for i in range(12):
        name = "regions" if i < 8 else "products"
        qs.append({"id": "perq_%d" % i, "category": name, "ordered": False, "compare": "set",
                   "schema": os.path.relpath(paths[name], HERE), "question": "which schema?",
                   "gold_sql": "select '%s'" % paths[name]})
    qs.append({"id": "perq_none", "category": "none", "ordered": False, "question": "no schema",
               "gold_sql": "select null"})
    qpath = os.path.join(d, "perq.jsonl")
    with open(qpath, "w") as f:
        f.write("".join(json.dumps(q) + "\n" for q in qs))
    a = run_eval.load_arm(arm)
    p = a.system_prompt(paths["regions"])
    assert "table regions" in p and "table products" not in p and "table orders" not in p, p[:300]
    assert "table orders" in a.system_prompt()
    # the executor sees each question's schema; one row equals two as a set; no schema -> variable unset
    s = run(env_args, tmp, "--arms", arm, "--sets", qpath, "--dry-run", "gold", "--run-id", "perq")
    g = s["results"][0]
    assert g["set"] == "perq" and g["n"] == 13 and g["wrong_silent"] == 1, g      # perq_none: 2 rows, a multiset
    assert g["by_category"]["regions"]["correct_first_try"] == 8, g
    assert g["by_category"]["products"]["correct_first_try"] == 4, g
    s = run(env_args, tmp, "--arms", arm, "--sets", qpath, "--dry-run", "gold", "--run-id", "perq2",
            "--categories", "regions,products", "--sample", "6", "--seed", "7")
    g = s["results"][0]
    assert g["n"] == 6 and g["by_category"]["regions"]["n"] == 4 and g["by_category"]["products"]["n"] == 2, g
    pick = lambda seed: [q["id"] for q in run_eval.sample(qs, 6, seed)]             # noqa: E731
    assert pick(7) == pick(7) and len({tuple(pick(i)) for i in range(8)}) > 1


def run(env_args, tmp, *extra):
    argv = ["--quiet", "--results-dir", os.path.join(tmp, "results")] + env_args + list(extra)
    return run_eval.main(argv)


def groups(summary):
    return {(g["arm"], g["set"]): g for g in summary["results"]}


@test("dry-run gold scores 100% correct_first_try on both sets, both arms")
def t_gold(env_args, tmp):
    s = run(env_args, tmp, "--dry-run", "gold", "--run-id", "gold")
    gs = groups(s)
    assert len(gs) == 4, list(gs)
    for k, g in gs.items():
        assert g["n"] >= 40 and g["correct_first_try"] == g["n"] and g["harness_errors"] == 0, (k, g)
        assert g["correct_first_try_rate"] == 1.0 and g["mean_turns"] == 1.0, (k, g)
    for f in ("records.jsonl", "summary.json", "summary.md"):
        assert os.path.getsize(os.path.join(tmp, "results", "gold", f)) > 0


@test("dry-run wrong scores 0% correct on traps")
def t_wrong(env_args, tmp):
    s = run(env_args, tmp, "--dry-run", "wrong", "--run-id", "wrong", "--sets", "traps")
    for k, g in groups(s).items():
        assert g["n"] >= 40 and g["correct_rate"] == 0.0 and g["wrong_silent"] == g["n"], (k, g)
        assert all(c["wrong_silent"] == c["n"] for c in g["by_category"].values())


def first_question(name):
    return json.loads(read("questions", name + ".jsonl").split("\n")[0])


@test("repair loop: error fed back, fixed on turn 2; never fixed -> failed at the turn limit")
def t_repair(env_args, tmp):
    q = first_question("traps")
    rd = os.path.join(tmp, "replay-repair")
    os.makedirs(rd)
    with open(os.path.join(rd, q["id"] + ".turn1.txt"), "w") as f:
        f.write("```sql\nSELECT no_such_column FROM orders\n```")
    with open(os.path.join(rd, q["id"] + ".turn2.txt"), "w") as f:
        f.write("Sorry.\n```sql\nSELECT 1\n```\nFixed:\n```sql\n%s\n```" % q["gold_sql"])
    s = run(env_args, tmp, "--backend", "replay", "--replay-dir", rd, "--run-id", "repair",
            "--sets", "traps", "--limit", "1", "--arms", "sql_raw")
    g = s["results"][0]
    assert g["correct_after_repair"] == 1 and g["mean_turns"] == 2.0, g
    rec = json.loads(read_abs(tmp, "results", "repair", "records.jsonl").strip())
    assert "no_such_column" in rec["turns"][0]["diagnostic"] and rec["turns"][1]["matches_gold"], rec

    for n in (2, 3):
        with open(os.path.join(rd, "%s.turn%d.txt" % (q["id"], n)), "w") as f:
            f.write("SELECT still_wrong FROM orders")          # no fence: the whole reply is the query
    s = run(env_args, tmp, "--backend", "replay", "--replay-dir", rd, "--run-id", "failed",
            "--sets", "traps", "--limit", "1", "--arms", "sql_raw")
    g = s["results"][0]
    assert g["failed"] == 1 and g["mean_turns"] == 3.0, g
    s = run(env_args, tmp, "--backend", "replay", "--replay-dir", rd, "--run-id", "failed2",
            "--sets", "traps", "--limit", "1", "--arms", "sql_raw", "--max-turns", "1")
    assert s["results"][0]["failed"] == 1 and s["results"][0]["mean_turns"] == 1.0

    # a missing reply is a harness error, not a model outcome
    s = run(env_args, tmp, "--backend", "replay", "--replay-dir", rd, "--run-id", "missing",
            "--sets", "traps", "--limit", "2", "--arms", "sql_raw", "--max-turns", "1")
    g = s["results"][0]
    assert g["harness_errors"] == 1 and g["n"] == 1, g


def read_abs(*parts):
    with open(os.path.join(*parts)) as f:
        return f.read()


@test("resume skips recorded questions")
def t_resume(env_args, tmp):
    run(env_args, tmp, "--dry-run", "gold", "--run-id", "resume", "--limit", "3", "--arms", "sql_raw")
    path = os.path.join(tmp, "results", "resume", "records.jsonl")
    assert read_abs(path).count("\n") == 6
    s = run(env_args, tmp, "--dry-run", "gold", "--run-id", "resume", "--limit", "5", "--arms", "sql_raw",
            "--resume")
    assert read_abs(path).count("\n") == 10
    assert all(g["n"] == 5 and g["correct_first_try"] == 5 for g in s["results"])
    try:
        run(env_args, tmp, "--dry-run", "gold", "--run-id", "resume", "--limit", "1")
    except SystemExit:
        pass
    else:
        raise AssertionError("re-using a run id without --resume must be refused")


FAKE_CLAUDE = r"""#!/usr/bin/env python3
import json, sys
a = sys.argv[1:]
json.dump({"argv": a, "stdin": sys.stdin.read()}, open(__LOG__, "a")); open(__LOG__, "a").write("\n")
assert "-p" in a and a[a.index("--tools") + 1] == "" and a[a.index("--model") + 1] == "claude-sonnet-5-5"
assert "{{SCHEMA}}" not in a[a.index("--system-prompt") + 1] and "CREATE TABLE orders" in a[a.index("--system-prompt") + 1]
print(json.dumps({"type": "result", "is_error": False, "result": "```sql\n" + __SQL__ + "\n```",
                  "usage": {"input_tokens": 100, "cache_read_input_tokens": 20, "output_tokens": 7}}))
"""


@test("claude-cli backend against a fake claude binary")
def t_claude_cli(env_args, tmp):
    q = first_question("ordinary")
    log = os.path.join(tmp, "claude.log")
    fake = os.path.join(tmp, "claude")
    with open(fake, "w") as f:
        f.write(FAKE_CLAUDE.replace("__LOG__", repr(log)).replace("__SQL__", repr(q["gold_sql"])))
    os.chmod(fake, os.stat(fake).st_mode | stat.S_IEXEC)
    s = run(env_args, tmp, "--backend", "claude-cli", "--claude-bin", fake, "--run-id", "cli",
            "--sets", "ordinary", "--limit", "1", "--arms", "sql_raw")
    g = s["results"][0]
    assert g["correct_first_try"] == 1 and g["usage_unit"] == "tokens", g
    assert g["mean_prompt"] == 120 and g["mean_completion"] == 7, g
    call = json.loads(read_abs(log).strip())
    assert call["stdin"] == "Question: " + q["question"], call["stdin"]
    assert s["meta"]["model"] == "claude-sonnet-5-5"


@test("anthropic-api backend against a local stub server")
def t_api(env_args, tmp):
    q = first_question("ordinary")
    seen = []

    class H(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            seen.append((self.path, dict(self.headers), body))
            if len(seen) == 1:                         # first call: overloaded, must be retried
                self.send_response(529)
                self.send_header("retry-after", "0")
                self.end_headers()
                self.wfile.write(b'{"type":"error"}')
                return
            sql = "SELECT broken FROM" if len(seen) == 2 else q["gold_sql"]
            out = json.dumps({"content": [{"type": "thinking", "thinking": ""},
                                          {"type": "text", "text": "```sql\n%s\n```" % sql}],
                              "stop_reason": "end_turn",
                              "usage": {"input_tokens": 50, "output_tokens": 5}}).encode()
            self.send_response(200)
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(out)

        def log_message(self, *a):
            pass

    srv = http.server.HTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    old = {k: os.environ.get(k) for k in ("ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL")}
    os.environ.update(ANTHROPIC_API_KEY="test-key-not-real",
                      ANTHROPIC_BASE_URL="http://127.0.0.1:%d" % srv.server_address[1])
    try:
        s = run(env_args, tmp, "--backend", "anthropic-api", "--run-id", "api", "--sets", "ordinary",
                "--limit", "1", "--arms", "sql_raw")
    finally:
        srv.shutdown()
        for k, v in old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    g = s["results"][0]
    assert g["correct_after_repair"] == 1 and g["usage_unit"] == "tokens" and g["mean_prompt"] == 100, g
    path, headers, body = seen[-1]
    headers = {k.lower(): v for k, v in headers.items()}
    assert path == "/v1/messages" and headers["x-api-key"] == "test-key-not-real"
    assert headers["anthropic-version"] and body["model"] == "claude-sonnet-5-5"
    assert set(body) == {"model", "max_tokens", "system", "messages"}, set(body)   # no sampling params
    assert [m["role"] for m in body["messages"]] == ["user", "assistant", "user"]
    assert "broken" in body["messages"][2]["content"] or "syntax error" in body["messages"][2]["content"]


@test("openai-compat backend against a local stub server")
def t_openai(env_args, tmp):
    q = first_question("ordinary")
    seen = []

    class H(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            seen.append((self.path, body))
            if len(seen) == 1:                         # first call: server busy, must be retried
                self.send_response(503)
                self.end_headers()
                self.wfile.write(b'{"error":"busy"}')
                return
            sql = "SELECT broken FROM" if len(seen) == 2 else q["gold_sql"]
            out = json.dumps({"choices": [{"message": {"role": "assistant", "content": "```sql\n%s\n```" % sql},
                                           "finish_reason": "stop"}],
                              "usage": {"prompt_tokens": 40, "completion_tokens": 5}}).encode()
            self.send_response(200)
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(out)

        def log_message(self, *a):
            pass

    srv = http.server.HTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    try:
        s = run(env_args, tmp, "--backend", "openai-compat", "--model", "local-test",
                "--openai-base-url", "http://127.0.0.1:%d/v1" % srv.server_address[1],
                "--extra-body", '{"grammar": "root ::= x"}', "--run-id", "oai", "--sets", "ordinary",
                "--limit", "1", "--arms", "sql_raw")
    finally:
        srv.shutdown()
    g = s["results"][0]
    assert g["correct_after_repair"] == 1 and g["usage_unit"] == "tokens" and g["mean_prompt"] == 80, g
    path, body = seen[-1]
    assert path == "/v1/chat/completions" and body["model"] == "local-test" and body["temperature"] == 0.0
    assert body["grammar"] == "root ::= x"
    assert [m["role"] for m in body["messages"]] == ["system", "user", "assistant", "user"]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    pg_scratch.add_conn_args(ap)
    ap.add_argument("--load", action="store_true", help="(re)load the fixture first; implied by --scratch")
    ap.add_argument("--keep", action="store_true", help="with --scratch: leave the cluster running")
    a = ap.parse_args()
    if a.scratch:
        pg_scratch.start(a.scratch, int(a.port or pg_scratch.DEFAULT_PORT))
    env = pg_scratch.conn_env(a)
    env_args = []
    for flag, key in (("--host", "PGHOST"), ("--port", "PGPORT"), ("--dbname", "PGDATABASE"), ("--user", "PGUSER")):
        if env.get(key):
            env_args += [flag, env[key]]
    tmp = tempfile.mkdtemp(prefix="pipette-eval-selftest-")
    try:
        if a.scratch or a.load:
            pg_scratch.load_fixture(env)
        t_generated(env, tmp)
        t_scoring(env, tmp)
        t_ambiguity(env, tmp)
        t_gen_ambiguity(env, tmp)
        t_executor(env, tmp)
        for t in (t_schema_per_question, t_gold, t_wrong, t_repair, t_resume, t_claude_cli, t_api, t_openai):
            t(env_args, tmp)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
        if a.scratch and not a.keep:
            pg_scratch.stop(a.scratch)
    for name, ok, msg in RESULTS:
        print("%s  %s%s" % ("PASS" if ok else "FAIL", name, "" if ok else "\n      " + msg))
    bad = sum(1 for r in RESULTS if not r[1])
    print("selftest: %d passed, %d failed" % (len(RESULTS) - bad, bad))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
