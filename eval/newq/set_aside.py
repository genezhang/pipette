#!/usr/bin/env python3
"""Take 20 questions out of the frozen set at random, in proportion to the areas, and write them to a page for a person to read.

  python3 set_aside.py --set DIR --out PAGE.md [--n 20]

They count as opened: they move from questions.jsonl to opened.jsonl. Prints counts only.
"""
import argparse, collections, json, os, random

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--set", required=True)
ap.add_argument("--out", required=True)
ap.add_argument("--n", type=int, default=20)
a = ap.parse_args()
path, opened = os.path.join(a.set, "questions.jsonl"), os.path.join(a.set, "opened.jsonl")
assert not os.path.exists(opened), "already done"
L = open(path, encoding="utf-8").readlines()
Q = [json.loads(x) for x in L]
by = collections.defaultdict(list)
for q in Q:
    by[q["area"]].append(q["id"])
share = {k: a.n * len(v) / len(Q) for k, v in by.items()}
take = {k: int(s) for k, s in share.items()}
for k in sorted(share, key=lambda k: take[k] - share[k])[:a.n - sum(take.values())]:
    take[k] += 1
rng = random.Random(20261226)
ids = {i for k in sorted(by) for i in rng.sample(sorted(by[k]), take[k])}
P = [q for q in Q if q["id"] in ids]
rng.shuffle(P)
cell = lambda v: "(empty)" if v is None else str(v).replace("|", "\\|")
with open(a.out, "w", encoding="utf-8") as f:
    f.write("# Twenty questions to read\n\nA sample of the new test questions for the bicycle maker's data warehouse. \"Today\" is 31 January 2014. For each one, please put a word after **Your view**:\n\n"
            "- `ok`: someone in this company could really ask this, and it is clear what is wanted\n- `odd`: clear, but nobody would ask it\n- `unclear`: it can be read in more than one way\n"
            "- `wrong`: the answer does not look right\n\nA few words on why help, but are not needed. Company terms are explained in `definitions.md`, in the same folder. You do not need to read the SQL.\n")
    for n, q in enumerate(P, 1):
        rows = q["gold_rows"]
        f.write("\n---\n\n## %d. (%s)\n\n%s\n\n**Your view:** \n\n**Answer** (%d row%s%s):\n\n" % (
            n, q["area"], q["question"].strip(), len(rows), "" if len(rows) == 1 else "s", ", first 12 shown" if len(rows) > 12 else ""))
        w = len(rows[0])
        f.write("|%s|\n|%s|\n" % ("|".join(" %d " % (i + 1) for i in range(w)), "|".join("---" for _ in range(w))))
        for r in rows[:12]:
            f.write("| %s |\n" % " | ".join(cell(v) for v in r))
        f.write("\n<details><summary>SQL</summary>\n\n```sql\n%s\n```\n\n</details>\n" % q["gold_sql"].strip())
with open(opened, "w", encoding="utf-8") as f:
    f.writelines(x for x, q in zip(L, Q) if q["id"] in ids)
os.chmod(path, 0o600)
with open(path, "w", encoding="utf-8") as f:
    f.writelines(x for x, q in zip(L, Q) if q["id"] not in ids)
os.chmod(path, 0o400)
print("for reading", take, "left closed", len(Q) - len(P), dict(collections.Counter(q["area"] for q in Q if q["id"] not in ids)))
