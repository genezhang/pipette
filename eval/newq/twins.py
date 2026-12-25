#!/usr/bin/env python3
"""Find questions of the closed set that ask the same thing. Prints counts only.

  python3 twins.py pairs --closed DIR --session DIR     similar pairs for a blind session (briefs/twins.md)
  python3 twins.py drop  --closed DIR --session DIR     take out the later one of each pair the session calls the same
"""
import argparse, collections, glob, json, os, re

STOP = set("the a an of in for to and or by is are was were what which how many much each per on with from at as that show list give we our us it than today january 31 2014".split())
ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("step", choices=("pairs", "drop"))
ap.add_argument("--closed", required=True)
ap.add_argument("--session", required=True)
a = ap.parse_args()
files = sorted(glob.glob(os.path.join(a.closed, "batch*_final.jsonl")), key=lambda p: int(re.search(r"batch(\d+)_", p)[1]))
done_file = os.path.join(a.closed, "twin_done.json")
done = json.load(open(done_file)) if os.path.exists(done_file) else {}     # "id id": verdict, from earlier rounds
F = [(p, json.loads(x)) for p in files for x in open(p, encoding="utf-8")]
if a.step == "pairs":
    W = [set(re.findall(r"[a-z0-9]+", r["question"].lower())) - STOP for _, r in F]
    P = []
    for i in range(len(F)):
        for j in range(i):
            if F[j][1]["id"] + " " + F[i][1]["id"] in done:
                continue
            if len(W[i] & W[j]) >= 0.35 * max(1, len(W[i] | W[j])) or F[i][1]["gold_rows"] == F[j][1]["gold_rows"]:
                P.append(dict(id=len(P) + 1, a=F[j][1]["question"], b=F[i][1]["question"], ids=[F[j][1]["id"], F[i][1]["id"]]))
    with open(os.path.join(a.closed, "twin_pairs.json"), "w") as f:
        json.dump({p["id"]: p["ids"] for p in P}, f)
    with open(os.path.join(a.session, "pairs.jsonl"), "w", encoding="utf-8") as f:
        f.writelines(json.dumps({k: p[k] for k in ("id", "a", "b")}, ensure_ascii=False) + "\n" for p in P)
    print(len(F), "questions,", len(P), "similar pairs")
else:
    ids = {int(k): v for k, v in json.load(open(os.path.join(a.closed, "twin_pairs.json"))).items()}
    V = {int(v["id"]): v["verdict"] for v in map(json.loads, open(os.path.join(a.session, "verdicts.jsonl"), encoding="utf-8"))}
    assert set(V) == set(ids) and set(V.values()) <= {"same", "different"}, "verdicts missing or unknown"
    done.update({" ".join(ids[k]): V[k] for k in ids})
    with open(done_file, "w") as f:
        json.dump(done, f)
    out = set()
    for k in sorted(ids):
        if V[k] == "same" and ids[k][0] not in out:
            out.add(ids[k][1])
    for p in files:
        rows = [r for q, r in F if q == p]
        with open(p, "w", encoding="utf-8") as f:
            f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in rows if r["id"] not in out)
    print("pairs", dict(collections.Counter(V.values())), "taken out", dict(collections.Counter(r["area"] for _, r in F if r["id"] in out)),
          "left", dict(collections.Counter(r["area"] for _, r in F if r["id"] not in out)), len(F) - len(out))
