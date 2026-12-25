#!/usr/bin/env python3
"""Put the public source questions of each area in a fixed random order, without near-twins (docs/design/new_questions.md §5).

  python3 -I draw.py --harvest DIR --used pilot_sources.jsonl --out sources.jsonl

DIR as for eval/pilot/draw_sources.py: ent/en.jsonl (EntSQL, CC BY 4.0) and spider2/lite.jsonl (Spider 2.0-lite, MIT). A pool is chosen by the
source's own domain label or by words naming the subject. A question that shares 60% of its words with one drawn for the pilot, or with one
already in a pool, is left out. Prints counts and no question.
"""
import argparse, collections, json, os, random, re

SEED = 20261225
SALES = r"\b(revenue|sales|profit|orders|customers?|margin)\b"
ap = argparse.ArgumentParser()
for f in ("harvest", "used", "out"):
    ap.add_argument("--" + f, required=True)
a = ap.parse_args()


def lines(p):
    with open(p, encoding="utf-8") as f:
        return [json.loads(x) for x in f if x.strip()]


def words(t):
    return set(re.findall(r"[a-z]{3,}", t.lower()))


def twin(x, y):
    return len(x & y) >= 0.6 * max(1, len(x | y))


used = lines(a.used)
ids, seen = {(r["source"], r["id"]) for r in used}, [words(r["text"]) for r in used]
ent = [dict(source="EntSQL", id=r["id"], domain=r["domain"], text=r["question"]) for r in lines(os.path.join(a.harvest, "ent/en.jsonl"))]
spider = [dict(source="Spider2-lite", id=r["instance_id"], domain=r["db"], text=r["question"]) for r in lines(os.path.join(a.harvest, "spider2/lite.jsonl"))]
POOLS = [("sales", [r for r in spider if re.search(SALES, r["text"], re.I)] + [r for r in ent if r["domain"] == "Management"]),
         ("ledger", [r for r in ent if r["domain"] == "Finance"]), ("staff", [r for r in ent if r["domain"] == "HR"])]
rng, out = random.Random(SEED), []
for area, pool in POOLS:
    pool = [r for r in pool if (r["source"], r["id"]) not in ids]
    n, kept = len(pool), 0
    rng.shuffle(pool)
    for r in pool:
        w = words(r["text"])
        if any(twin(w, o) for o in seen):
            continue
        seen.append(w)
        kept += 1
        out.append(dict(area=area, order=kept, **r))
    print("%-7s %4d unused, %4d without near-twins" % (area, n, kept), dict(collections.Counter(r["source"] for r in out if r["area"] == area)))
with open(a.out, "w", encoding="utf-8") as f:
    f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in out)
