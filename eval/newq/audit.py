#!/usr/bin/env python3
"""The recheck of the references after a run (docs/design/new_questions.md §7). Prints counts and never a question.

  python3 audit.py deal  --questions Q.jsonl --ids IDS.json --docs DIR --sessions DIR --per 25
  python3 audit.py judge --questions Q.jsonl --ids IDS.json --sessions DIR --db SOCKET_DIR:PORT:DB:ROLE --out AUDITED.jsonl

Every question goes to two sessions, x1_K and x2_K, in a different order. They see the question, the description, the definitions and the database, neither the
reference nor any answer of the test. A reference changes only if both reach the same result and it is not the reference's; then it changes for all versions."""
import argparse, collections, json, os, random, shutil, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import same_rows  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("step", choices=["deal", "judge"])
for f in ("questions", "ids", "sessions"):
    ap.add_argument("--" + f, required=True)
ap.add_argument("--docs")
ap.add_argument("--per", type=int, default=25)
ap.add_argument("--db")
ap.add_argument("--out")
a = ap.parse_args()
read = lambda p: [json.loads(x) for x in open(p, encoding="utf-8") if x.strip()]


def write(p, rows):
    with open(p, "w", encoding="utf-8") as f:
        f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)


Q = read(a.questions)
ids = sorted(json.load(open(a.ids)))
by = {q["id"]: q for q in Q}
if a.step == "deal":
    k = -(-len(ids) // a.per)
    for reader in (1, 2):
        order = random.Random(reader).sample(ids, len(ids))
        for i in range(k):
            d = os.path.join(a.sessions, "x%d_%d" % (reader, i + 1))
            os.makedirs(d)                       # never into a folder that was used
            for n in ("description.md", "definitions.md"):
                shutil.copy(os.path.join(a.docs, n), d)
            write(os.path.join(d, "questions.jsonl"), [dict(id=j, question=by[j]["question"]) for j in order[i::k]])
    print(len(ids), "questions, twice, in", 2 * k, "sessions")
    sys.exit()

host, port, db, role = a.db.split(":")


def run(sql):
    import csv, io, subprocess
    if "\\" in sql:
        return None
    env = dict(os.environ, PGOPTIONS="-c statement_timeout=60000 -c default_transaction_read_only=on")
    p = subprocess.run(["psql", "-X", "-q", "-h", host, "-p", port, "-U", role, "-d", db, "-v", "ON_ERROR_STOP=1", "--csv", "-t", "-P", r"null=\N", "-c", sql.strip().rstrip(";")],
                       env=env, capture_output=True, text=True)
    return None if p.returncode else [[None if c == r"\N" else c for c in r] for r in csv.reader(io.StringIO(p.stdout))]


got = [{}, {}]
for n in sorted(os.listdir(a.sessions)):
    if n[:3] in ("x1_", "x2_"):
        p = os.path.join(a.sessions, n, "answers.jsonl")
        for r in read(p) if os.path.exists(p) else []:
            got[int(n[1]) - 1][r["id"]] = r
c, area, doubt = collections.Counter(), collections.defaultdict(collections.Counter), 0
for i in ids:
    q = by[i]
    one, two = (run(g[i]["sql"]) if i in g else None for g in got)
    same = lambda x, y: x is not None and y is not None and same_rows(x, y, q["ordered"], q["money"])
    ok = [same(q["gold_rows"], one), same(q["gold_rows"], two)]
    v = ("both give the reference" if all(ok) else "one gives the reference" if any(ok) else "no answer from one or both" if one is None or two is None
         else "both give the same other result" if same(one, two) else "two different other results")
    if v == "both give the same other result":
        q.update(gold_before=q["gold_rows"], gold_rows=one, gold_sql_before=q["gold_sql"], gold_sql=got[0][i]["sql"])
    q["audit"] = v
    c[v] += 1
    area[q["category"]][v] += 1
    doubt += any((g.get(i) or {}).get("doubt") for g in got)
write(a.out, Q)
print(len(ids), "questions;", dict(c), "; doubt noted on", doubt)
for k in area:
    print("  ", k, dict(area[k]))
