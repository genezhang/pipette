"""Re-score stored BIRD records with a column-tolerant rule: the answer counts if some choice of its
columns, taken as distinct rows, equals gold's distinct rows (extra columns are forgiven).

A rough check only: it reads the rows a record stores (the first 50), so an answer with more rows
can only miss, and it ignores the float tolerance. `rescore_verified.py` runs such queries again."""
import os
import sys, os, json, shlex, itertools, concurrent.futures
sys.path.insert(0, os.getcwd())
import run_eval, scoring
B = os.environ.get("PIPETTE_BIRD_DIR", "bird-work")  # the setup_bird.py working directory
env = dict(os.environ)
qs = {q["id"]: q for q in run_eval.load_set("bird")}
cmd = shlex.split("python3 executors/sql_psql.py")
with concurrent.futures.ThreadPoolExecutor(8) as p:
    gold = dict(zip(qs, p.map(lambda q: run_eval.run_executor(cmd, q["gold_sql"], run_eval.question_env(env, q))["rows"], qs.values())))
def contains(g, x):
    g = set(scoring.canon_rows(g)); x = list(set(scoring.canon_rows(x)))
    if not g or not x: return not g and not x
    n, m = len(next(iter(g))), len(x[0])
    if m < n or m > 8: return False
    gs = [frozenset(r[i] for r in g) for i in range(n)]; xs = [frozenset(r[j] for r in x) for j in range(m)]
    cands = [[j for j in range(m) if xs[j] == gs[i]] for i in range(n)]
    for perm in itertools.islice(itertools.product(*cands), 2000):
        if len(set(perm)) == n and set(tuple(r[j] for j in perm) for r in x) == g: return True
    return False
for path in sys.argv[1:]:
    arms = {}
    for l in open(path):
        r = json.loads(l); a = arms.setdefault(r["arm"], [0, 0, 0])
        ok = r["outcome"].startswith("correct"); t = r["turns"][-1]
        soft = ok or (t.get("status") == "ok" and contains(gold[r["id"]], t.get("rows") or []))
        a[0] += 1; a[1] += ok; a[2] += soft
    for k, (n, s, f) in arms.items():
        print("%-44s %-11s n=%d strict %.1f%% column-tolerant %.1f%%" % (path.split("/")[-2], k, n, 100*s/n, 100*f/n))
