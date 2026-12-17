"""Paired comparison of a Pipette arm with its SQL arm on BIRD, against gold and audited answers.

Scores every distinct question of each run twice, against the benchmark's gold and against the blind
audit's accepted answers (the rule of rescore_verified.py), then counts the questions only one arm got
right and gives an exact two-sided sign test on those counts. The run and arm pairs are listed in
`pairs` below; a run whose records are not given is skipped. Used for the technical report in
docs/papers/pipette/.

    eval "$(python3 bird/setup_bird.py env DIR)"
    PIPETTE_BIN_DIR=... python3 bird/paired_verified.py ACCEPTED.jsonl RUN/records.jsonl...
"""
import sys, os, json, shlex, concurrent.futures
sys.path.insert(0, os.getcwd())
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



from math import comb
def p2(a,b):
    n=a+b
    if n==0: return 1.0
    k=min(a,b); return min(1.0, 2*sum(comb(n,j) for j in range(k+1))/2**n)
per={}
for path in sys.argv[2:]:
    recs=[json.loads(l) for l in open(path)]
    recs=[r for r in recs if r["outcome"]!=run_eval.HARNESS_ERROR]
    with concurrent.futures.ThreadPoolExecutor(8) as p:
        answers=list(p.map(lambda r: full_rows(path, r, r["turns"][-1]), recs))
    run=os.path.basename(os.path.dirname(os.path.abspath(path)))
    for r,got in zip(recs,answers):
        i=r["id"]; q=qs[i]
        if i in acc and i not in rows: continue
        key=(run,r["arm"])
        d=per.setdefault(key,{})
        if i in d: continue
        t=r["turns"][-1]
        gold=r["outcome"].startswith("correct")
        aud=(t.get("status")=="ok" and any(scoring.compare(g,got,q["ordered"],as_set=q.get("compare")=="set",float_tolerance=q.get("float_tolerance"))[0] for g in rows[i])) if i in rows else gold
        d[i]=(gold,aud)
pairs=[("bird_fable_full_v0s","pipette_fb","sql_fb"),("bird_fable_conv_v0s","pipette_conv","sql_conv"),("bird_sonnet_full_v0p","pipette_fb","sql_fb"),("bird_sonnet_conv_v0s","pipette_conv","sql_conv"),("bird_sonnet_ent_v0t","pipette_ent","sql_ent"),("bird_haiku_full_v0p","pipette_fb","sql_fb"),("bird_haiku_conv_v0s","pipette_conv","sql_conv"),("bird_haiku_ent_v0t","pipette_ent","sql_ent")]
for run,a,b in pairs:
    A=per.get((run,a)); B=per.get((run,b))
    if not A or not B: continue
    ids=[i for i in A if i in B]
    for k,name in ((0,"gold"),(1,"audited")):
        pa=sum(A[i][k] and not B[i][k] for i in ids); pb=sum(B[i][k] and not A[i][k] for i in ids)
        print("%-24s %-8s n=%d  P %.1f%%  S %.1f%%  P-only %d  S-only %d  p=%.3f"%(run,name,len(ids),100*sum(A[i][k] for i in ids)/len(ids),100*sum(B[i][k] for i in ids)/len(ids),pa,pb,p2(pa,pb)))
