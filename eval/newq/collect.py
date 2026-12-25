#!/usr/bin/env python3
"""Move questions from one blind session to the next, and compare the two answers. Prints counts and never a question.

  python3 collect.py to-check  --batch 1 --writers sales=DIR ledger=DIR ... --checkers DIR DIR
  python3 collect.py to-answer --batch 1 --checkers DIR DIR --answerers DIR DIR
  python3 collect.py compare   --batch 1 --checkers DIR DIR --answerers DIR DIR --settler DIR
  python3 collect.py finish    --batch 1 --settler DIR

Everything is kept in --closed (outside the repository), one file per batch and step. The SQL is run as a role that can only read.
"""
import argparse, collections, json, os, random, re, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from score import same_rows  # noqa: E402

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("step", choices=["to-check", "to-answer", "compare", "finish"])
ap.add_argument("--batch", type=int, required=True)
ap.add_argument("--closed", required=True)
ap.add_argument("--db", required=True, help="socket directory:port:dbname:role")
for f in ("writers", "checkers", "answerers"):
    ap.add_argument("--" + f, nargs="+", default=[])
ap.add_argument("--settler")
a = ap.parse_args()
HOST, PORT, DB, ROLE = a.db.split(":")
count = collections.Counter


def read(p):
    with open(p, encoding="utf-8") as f:
        return [json.loads(x) for x in f if x.strip()]


def write(p, rows):
    with open(p, "w", encoding="utf-8") as f:
        f.writelines(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)


def kept(step):
    return os.path.join(a.closed, "batch%d_%s.jsonl" % (a.batch, step))


def run(sql):
    """Rows as lists of text in the query's column order, or an error."""
    sql = sql.strip().rstrip(";")
    if "\\" in sql:
        return None, "backslash"
    env = dict(os.environ, PGOPTIONS="-c statement_timeout=60000 -c default_transaction_read_only=on")
    p = subprocess.run(["psql", "-X", "-q", "-h", HOST, "-p", PORT, "-U", ROLE, "-d", DB, "-v", "ON_ERROR_STOP=1", "--csv", "-t", "-P", r"null=\N", "-c", sql], env=env,
                       capture_output=True, text=True)
    if p.returncode:
        return None, p.stderr.strip()[:300]
    import csv, io
    return [[None if c == r"\N" else c for c in r] for r in csv.reader(io.StringIO(p.stdout))], None


def split(rows, dirs, name):
    """Deal the questions out in turn, so that each session gets every area."""
    for i, d in enumerate(dirs):
        write(os.path.join(d, name), rows[i::len(dirs)])


if a.step == "to-check":
    rows = []
    for w in a.writers:
        area, d = w.split("=")
        q = read(os.path.join(d, "questions.jsonl"))
        skipped = read(os.path.join(d, "skipped.jsonl")) if os.path.exists(os.path.join(d, "skipped.jsonl")) else []
        rows += [dict(id="%s-%d%02d" % (area, a.batch, i + 1), area=area, source=r["source"], source_id=r["source_id"], question=r["question"], ordered=r["ordered"]) for i, r in enumerate(q)]
        print("%-7s %2d adapted or written, %2d skipped" % (area, len(q), len(skipped)))
        bad = [i for i, r in enumerate(q) if "Return these columns" not in r["question"]]
        if bad:
            print("   without a list of columns:", bad)
    write(kept("written"), rows)
    split([{k: r[k] for k in ("id", "question", "ordered")} for r in rows], a.checkers, "questions.jsonl")
elif a.step == "to-answer":
    Q = {r["id"]: r for r in read(kept("written"))}
    got = {r["id"]: r for d in a.checkers for r in read(os.path.join(d, "checked.jsonl"))}
    if set(got) != set(Q):
        sys.exit("missing %s, unknown %s" % (sorted(set(Q) - set(got)), sorted(set(got) - set(Q))))
    print("verdicts", dict(count(r["verdict"] for r in got.values())), "traps", sum(bool(r.get("trap")) for r in got.values() if r["verdict"] != "drop"))
    rows = [dict(Q[i], **{k: r.get(k) for k in ("verdict", "why", "question", "ordered", "sql", "money", "trap", "wrong_sql", "mistake")}) for i, r in got.items()]
    write(kept("checked"), rows)
    split([{"id": r["id"], "question": r["question"]} for r in rows if r["verdict"] != "drop"], a.answerers, "questions.jsonl")
elif a.step == "compare":
    C = [r for r in read(kept("checked")) if r["verdict"] != "drop"]
    A = {r["id"]: r for d in a.answerers for r in read(os.path.join(d, "answers.jsonl"))}
    rng, differ, same, out = random.Random(a.batch), [], 0, collections.Counter()
    for r in C:
        one, e1 = run(r["sql"])
        two, e2 = run(A[r["id"]]["sql"]) if r["id"] in A else (None, "no answer")
        wrong, _ = run(r["wrong_sql"]) if r.get("trap") and r.get("wrong_sql") else (None, None)
        r["sql2"], r["doubt"] = A.get(r["id"], {}).get("sql"), A.get(r["id"], {}).get("doubt") or ""
        r["trap"] = bool(r.get("trap")) and wrong is not None and one is not None and not same_rows(one, wrong, r["ordered"], r["money"] or ())
        out["first query fails"] += one is None
        out["second query fails or is missing"] += two is None
        out["doubt noted"] += bool(r["doubt"])
        r["agree"] = one is not None and two is not None and same_rows(one, two, r["ordered"], r["money"] or ())
        r["gold_rows"] = one if r["agree"] else None
        same += r["agree"]
        if not r["agree"]:
            pair = [r["sql"], r["sql2"]]
            r["swapped"] = rng.random() < .5
            if r["swapped"]:
                pair.reverse()
            differ.append(dict(id=r["id"], question=r["question"], a=pair[0], b=pair[1]))
    write(kept("compared"), C)
    write(os.path.join(a.settler, "differ.jsonl"), differ)
    print("%d questions, both answers agree on %d; by area" % (len(C), same), dict(count(r["area"] for r in C if r["agree"])), dict(out))
else:
    C = {r["id"]: r for r in read(kept("compared"))}
    for s in read(os.path.join(a.settler, "settled.jsonl")) if os.path.exists(os.path.join(a.settler, "settled.jsonl")) else []:
        r = C[s["id"]]
        r["settled"] = s["right"] if s["right"] not in "ab" else ("first" if (s["right"] == "a") != r["swapped"] else "second")
        r["settled_why"] = s["why"]
        if s["right"] != "open":
            rows, err = run(s["sql"])
            if rows is None:
                r["settled"] = "open"
            else:
                r["sql"], r["gold_rows"] = s["sql"], rows
    ok = [r for r in C.values() if r["gold_rows"] is not None and 0 < len(r["gold_rows"]) <= 50]
    print("settled", dict(count(r.get("settled") for r in C.values() if not r["agree"])))
    print("kept %d of %d" % (len(ok), len(read(kept("written")))), dict(count(r["area"] for r in ok)), "traps", sum(r["trap"] for r in ok), "rows per answer, median", sorted(len(r["gold_rows"]) for r in ok)[len(ok) // 2])
    write(kept("final"), [dict(id=r["id"], area=r["area"], source=r["source"], source_id=r["source_id"], question=r["question"], ordered=r["ordered"], money=r["money"] or [], gold_sql=r["sql"],
                               gold_rows=r["gold_rows"], trap=r["trap"], mistake=r["mistake"] if r["trap"] else "", settled=r.get("settled", "")) for r in ok])
