"""Re-score stored BIRD records against audited answers.

For a question the blind audit judged `gold_wrong` or `underdetermined`, an answer is correct when it
equals any of the audit's accepted results (for `gold_wrong` those exclude the benchmark's own
answer); questions with no accepted answer are left out. Every other question keeps the benchmark's
gold. The accepted queries quote benchmark text and are not in the repository: pass the file.

A record keeps only the first rows of an answer, so an answer with more rows than it stores is run
again with its arm's executor to get all of them. For a Pipette arm set PIPETTE_BIN_DIR to a directory
of binaries named pipette_<build> (the build is the part of the run id that starts with `v`), or
PIPETTE_BIN.

    eval "$(python3 bird/setup_bird.py env DIR)"; python3 bird/rescore_verified.py ACCEPTED.jsonl RECORDS.jsonl...
"""
import sys, os, json, shlex, concurrent.futures
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import run_eval, scoring

qs = {q["id"]: q for q in run_eval.load_set("bird")}
acc = {}
for l in open(sys.argv[1]):
    d = json.loads(l)
    if d["verdict"] != "gold_ok":
        acc[d["id"]] = d["accepted"]
cmd = shlex.split("python3 executors/sql_psql.py")
jobs = [(i, s) for i, ss in acc.items() for s in ss]
with concurrent.futures.ThreadPoolExecutor(8) as p:
    res = list(p.map(lambda j: run_eval.run_executor(cmd, j[1], run_eval.question_env(dict(os.environ), qs[j[0]])), jobs))
rows, bad = {}, 0
for (i, _), r in zip(jobs, res):
    if r["status"] == "ok":
        rows.setdefault(i, []).append(r["rows"])
    else:
        bad += 1
print("accepted queries: %d run, %d failed; questions re-keyed %d, left out %d"
      % (len(jobs), bad, len(rows), len(acc) - len(rows)))
def full_rows(path, r, t):
    """All rows of the final answer: the stored ones, or the query run again when they were cut."""
    stored = t.get("rows") or []
    if t.get("status") != "ok" or (t.get("row_count") or 0) <= len(stored):
        return stored
    arm = json.load(open(os.path.join(run_eval.HERE, "arms", r["arm"] + ".json")))
    env = dict(os.environ)
    env.update(arm.get("env") or {})
    run_id = os.path.basename(os.path.dirname(os.path.abspath(path)))
    build = next((x for x in reversed(run_id.split("_")) if x.startswith("v")), "")
    cand = os.path.join(os.environ.get("PIPETTE_BIN_DIR", ""), "pipette_" + build)
    if os.path.exists(cand):
        env["PIPETTE_BIN"] = cand
    res = run_eval.run_executor(arm["executor"], t["query"], run_eval.question_env(env, qs[r["id"]]))
    if res.get("status") != "ok":
        raise SystemExit("re-running %s %s failed: %s" % (r["arm"], r["id"], res.get("diagnostic")))
    return res["rows"]


for path in sys.argv[2:]:
    arms = {}
    recs = [json.loads(l) for l in open(path)]
    recs = [r for r in recs if r["outcome"] != run_eval.HARNESS_ERROR]
    with concurrent.futures.ThreadPoolExecutor(8) as p:
        answers = list(p.map(lambda r: full_rows(path, r, r["turns"][-1]), recs))
    for r, got in zip(recs, answers):
        a = arms.setdefault(r["arm"], [0, 0, 0])
        q, i = qs[r["id"]], r["id"]
        if i in acc and i not in rows:
            continue
        t = r["turns"][-1]
        if i in rows:
            ok = t.get("status") == "ok" and any(
                scoring.compare(g, got, q["ordered"], as_set=q.get("compare") == "set",
                                float_tolerance=q.get("float_tolerance"))[0] for g in rows[i])
        else:
            ok = r["outcome"].startswith("correct")
        a[0] += 1; a[1] += ok; a[2] += r["outcome"].startswith("correct")
    for k, (n, c, raw) in sorted(arms.items()):
        print("%-28s %-13s n=%d  audited answers %.1f%%  (benchmark gold on the same questions %.1f%%)"
              % (os.path.basename(os.path.dirname(os.path.abspath(path))), k, n, 100 * c / n, 100 * raw / n))
