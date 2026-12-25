#!/usr/bin/env python3
"""Make the harness's question file and schema file from the finished batches. Prints counts only.

  python3 build_set.py --closed DIR --docs DIR --out DIR [conn flags]

--docs holds description.md and definitions.md. The schema file has every table and column with types, keys and the values of short text columns.
"""
import argparse, collections, glob, json, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
import pg_scratch  # noqa: E402

TODAY = " Today is 31 January 2014."
ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
for f in ("closed", "docs", "out"):
    ap.add_argument("--" + f, required=True)
pg_scratch.add_conn_args(ap)
a = ap.parse_args()
env = pg_scratch.conn_env(a)


def query(sql):
    return json.loads(pg_scratch.psql(env, "select coalesce(json_agg(row_to_json(zz_)), '[]') from (%s) zz_" % sql).stdout)


cols = collections.OrderedDict()
for r in query("select c.relname t, a.attname c, format_type(a.atttypid, a.atttypmod) ty, a.attnotnull nn from pg_attribute a join pg_class c on c.oid = a.attrelid "
               "where c.relnamespace = 'public'::regnamespace and c.relkind = 'r' and a.attnum > 0 and not a.attisdropped order by c.relname, a.attnum"):
    cols.setdefault(r["t"], []).append(r)
cons = query("select k.contype ty, c.relname t, f.relname ft, "
             "(select json_agg(a.attname order by x.o) from unnest(k.conkey) with ordinality x(n, o) join pg_attribute a on a.attrelid = k.conrelid and a.attnum = x.n) cols, "
             "(select json_agg(a.attname order by x.o) from unnest(k.confkey) with ordinality x(n, o) join pg_attribute a on a.attrelid = k.confrelid and a.attnum = x.n) fcols "
             "from pg_constraint k join pg_class c on c.oid = k.conrelid left join pg_class f on f.oid = k.confrelid where k.contype in ('p', 'u', 'f') order by k.conname")
tables = []
for t, cs in cols.items():
    out = []
    for r in cs:
        c = dict(name=r["c"], type=r["ty"], nullable=not r["nn"])
        if r["ty"] == "text":
            v = [x["v"] for x in query('select "%s" v from "%s" where "%s" is not null group by 1 limit 13' % (r["c"], t, r["c"]))]
            if 0 < len(v) <= 12 and all(len(x) <= 24 for x in v):
                c["values"] = sorted(v)
        out.append(c)
    k = [x for x in cons if x["t"] == t]
    tables.append(dict(name=t, columns=out, primary_key=next((x["cols"] for x in k if x["ty"] == "p"), []), unique=[x["cols"] for x in k if x["ty"] == "u"],
                       foreign_keys=[dict(columns=x["cols"], references=dict(table=x["ft"], columns=x["fcols"])) for x in k if x["ty"] == "f"]))
schema = os.path.join(os.path.abspath(a.out), "schema.json")
with open(schema, "w") as f:
    json.dump(dict(tables=tables), f, indent=1)
for d in ("description.md", "definitions.md"):
    with open(os.path.join(a.docs, d), encoding="utf-8") as f, open(os.path.join(a.out, d), "w", encoding="utf-8") as g:
        g.write(f.read())
Q = [json.loads(x) for p in sorted(glob.glob(os.path.join(a.closed, "batch*_final.jsonl"))) for x in open(p, encoding="utf-8")]
assert len({q["id"] for q in Q}) == len(Q)
with open(os.path.join(a.out, "questions.jsonl"), "w", encoding="utf-8") as f:
    for q in Q:
        f.write(json.dumps(dict(q, category=q["area"], question=q["question"].strip() + ("" if re.search("today is 31 january 2014", q["question"], re.I) else TODAY), dbname=env["PGDATABASE"],
                                schema=schema), ensure_ascii=False) + "\n")
print(len(tables), "tables,", len(Q), "questions,", dict(collections.Counter(q["area"] for q in Q)))
