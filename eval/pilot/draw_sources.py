#!/usr/bin/env python3
"""Draw source questions for the pilot, at random within each area, from public question sets.

  python3 -I draw_sources.py --harvest DIR --out FILE.jsonl [--seed 20261222]

DIR holds the downloaded files, which are not in this repository:
  ent/en.jsonl         EntSQL, release 2026-12-13 (CC BY 4.0)
                       huggingface.co/datasets/XuWave/Rethinking_Enterprise_Text_to_SQL
  spider2/lite.jsonl   Spider 2.0-lite (MIT)      github.com/xlang-ai/Spider2
  ehr/mimic_iii.json, ehr/eicu.json   EHRSQL, train split (CC BY 4.0)   github.com/glee4810/EHRSQL

A pool is chosen by subject only (a source's own domain label, or words naming the subject). Nothing looks at whether one of
our rules would matter to a question. More are drawn than needed, since some do not carry over to our databases.
"""
import argparse, json, os, random, re

ap = argparse.ArgumentParser()
ap.add_argument("--harvest", required=True)
ap.add_argument("--out", required=True)
ap.add_argument("--seed", type=int, default=20261222)
a = ap.parse_args()
rng = random.Random(a.seed)


def lines(p):
    with open(os.path.join(a.harvest, p)) as f:
        return [json.loads(x) for x in f]


ent = [dict(source="EntSQL", id=r["id"], domain=r["domain"], text=r["question"]) for r in lines("ent/en.jsonl")]
spider = [dict(source="Spider2-lite", id=r["instance_id"], domain=r["db"], text=r["question"]) for r in lines("spider2/lite.jsonl")]
ehr, seen = [], set()
for f in ("mimic_iii", "eicu"):
    with open(os.path.join(a.harvest, "ehr/%s.json" % f)) as h:
        for r in json.load(h):
            key = (r["q_tag"], tuple(r["t_tag"]))  # one question for each pair of a pattern and its time expressions
            if any(r["t_tag"]) and key not in seen:
                seen.add(key)
                ehr.append(dict(source="EHRSQL", id="%s/%s" % (f, r["id"]), domain=f, text=r["question"]))


def about(rows, words):
    return [r for r in rows if re.search(words, r["text"], re.I)]


SALES = r"\b(revenue|sales|profit|orders?|customers?|margin)\b"
SUBS = r"subscri|churn|retention|retained|active (users|customers)|cohort|renew|billing"
STOCK = r"\binventory\b|\bstock (level|on|quant)|\bwarehouse|\bpicked|\bin stock|replenish"
dom = lambda *d: [r for r in ent if r["domain"] in d]
PLAN = [  # area, [(pool, how many)]
    ("accounting", [(dom("Finance"), 28), (dom("Treasury"), 22)]),
    ("sales", [(dom("Management"), 25), (about(spider, SALES), 25)]),
    ("inventory", [(about(spider, STOCK), 8), (dom("Finance", "Treasury", "Management") + about(spider, SALES), 32)]),
    ("subscriptions", [(about(spider, SUBS), 14), (dom("Finance", "Treasury", "Management") + about(spider, SALES), 26)]),
    ("time", [(ehr, 40)]),
]
used, out = set(), []
for area, pools in PLAN:
    rows = []
    for pool, n in pools:
        free = [r for r in pool if (r["source"], r["id"]) not in used]
        got = rng.sample(free, min(n, len(free)))
        used.update((r["source"], r["id"]) for r in got)
        rows += got
    rng.shuffle(rows)
    out += [dict(area=area, order=i + 1, **r) for i, r in enumerate(rows)]
with open(a.out, "w") as f:
    for r in out:
        f.write(json.dumps(r, ensure_ascii=False) + "\n")
print({p[0]: sum(r["area"] == p[0] for r in out) for p in PLAN}, "EHRSQL patterns", len(ehr))
