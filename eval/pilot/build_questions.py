#!/usr/bin/env python3
"""Turn the checked questions into a question set for run_eval.py, with one schema file per database.

  python3 build_questions.py --drafts DIR --out DIR [conn flags]

DIR holds questions_w*.jsonl (writers), checked_c*.jsonl (checkers' reading, right SQL and likely wrong SQL) and answers_c*.jsonl
(a second, separate answer). Both answers must agree or the build stops. The schema files hold the tables and columns the descriptions
name, with types, keys and the values of short text columns, and no explanation: that is all S0 sees. The main set (at most CAP
traps for one mistake, see PLAN.md) is marked `"main": true`.
"""
import argparse, glob, json, os, random, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
import pg_scratch  # noqa: E402
from score import same_rows  # noqa: E402

CAP, SEED = 15, 20261223
DISPLAY_ONLY = {"time-01", "time-13", "time-20"}   # the right moment, shown in the wrong zone (PLAN.md)
KINDS = [("time zone", r"UTC|Pacific"), ("draft or cancelled", r"posted|drafts"), ("currency", r"currency|Canadian"),
         ("contact person", r"contact person"), ("units", r"dozen|unit|factor"), ("end date", r"ended_on|ended exactly"),
         ("trial", r"free trial"), ("window start", r"look back on")]
FORMAT = " Write a month as YYYY-MM and a fiscal quarter as a number from 1 to 4." 


def kind(why):
    return next((k for k, p in KINDS if re.search(p, why)), "other")


def rows(p):
    with open(p, encoding="utf-8") as f:
        return [json.loads(x) for x in f if x.strip()]


def described(path):
    table, out = None, {}
    for line in open(path, encoding="utf-8"):
        if line.startswith("#"):
            m = re.match(r"### `(\w+)`", line)
            table = m and m.group(1)
            if table:
                out[table] = []
        elif table and line.startswith("| `"):
            out[table] += re.findall(r"`(\w+)`", line.split("|")[1])
    return out


def query(env, sql):
    out = pg_scratch.psql(env, "select coalesce(json_agg(row_to_json(zz_)), '[]') from (%s) zz_" % sql).stdout
    return json.loads(out)


def schema(env, desc, odoo):
    want = {t: (["id"] if odoo and t not in ("sale_order_line_invoice_rel",) else []) + c for t, c in described(desc).items()}
    cols = {}
    for r in query(env, "select c.relname t, a.attname c, format_type(a.atttypid, a.atttypmod) ty, a.attnotnull nn, a.attnum n "
                        "from pg_attribute a join pg_class c on c.oid = a.attrelid join pg_namespace s on s.oid = c.relnamespace "
                        "where s.nspname = 'public' and c.relkind = 'r' and a.attnum > 0 and not a.attisdropped"):
        cols.setdefault(r["t"], {})[r["c"]] = r
    cons = query(env, "select k.contype ty, c.relname t, f.relname ft, "
                      "(select json_agg(a.attname order by x.o) from unnest(k.conkey) with ordinality x(n, o) join pg_attribute a "
                      " on a.attrelid = k.conrelid and a.attnum = x.n) cols, "
                      "(select json_agg(a.attname order by x.o) from unnest(k.confkey) with ordinality x(n, o) join pg_attribute a "
                      " on a.attrelid = k.confrelid and a.attnum = x.n) fcols "
                      "from pg_constraint k join pg_class c on c.oid = k.conrelid left join pg_class f on f.oid = k.confrelid "
                      "where k.contype in ('p', 'u', 'f')")
    tables = []
    for t, names in want.items():
        names = [n for i, n in enumerate(names) if n not in names[:i]]
        mine = [k for k in cons if k["t"] == t and set(k["cols"]) <= set(names)]
        out = []
        for n in names:
            c = dict(name=n, type=cols[t][n]["ty"], nullable=not cols[t][n]["nn"])
            if re.match(r"character varying|text$", c["type"]):
                v = query(env, 'select "%s" v from "%s" where "%s" is not null group by 1 limit 13' % (n, t, n))
                if 0 < len(v) <= 12 and all(len(x["v"]) <= 24 for x in v) and not re.search("name|ref|origin|code|login", n):
                    c["values"] = sorted(x["v"] for x in v)
            out.append(c)
        tables.append(dict(name=t, columns=out, primary_key=next((k["cols"] for k in mine if k["ty"] == "p"), []),
                           unique=[k["cols"] for k in mine if k["ty"] == "u"],
                           foreign_keys=[dict(columns=k["cols"], references=dict(table=k["ft"], columns=k["fcols"]))
                                         for k in mine if k["ty"] == "f" and k["ft"] in want]))
    return dict(tables=tables)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--drafts", required=True)
    ap.add_argument("--out", required=True)
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    base = pg_scratch.conn_env(a)
    env = {d: dict(base, PGDATABASE=d) for d in ("pilot_odoo", "pilot_subs")}
    for d, f in (("pilot_odoo", "odoo"), ("pilot_subs", "subscriptions")):
        with open(os.path.join(a.out, "schema_%s.json" % f), "w") as h:
            json.dump(schema(env[d], os.path.join(HERE, "descriptions", f + ".md"), f == "odoo"), h, indent=1)
    get = lambda pat: {r["id"]: r for p in sorted(glob.glob(os.path.join(a.drafts, pat))) for r in rows(p)}
    written, checked, second = get("questions_w*.jsonl"), get("checked_c*.jsonl"), get("answers_c*.jsonl")
    assert set(written) == set(checked) == set(second), "the three sets of files cover different questions"
    out = []
    for i, c in checked.items():
        w = written[i]
        gold = pg_scratch.psql(dict(env[w["db"]], PGOPTIONS="-c default_transaction_read_only=on"),
                               "select coalesce(json_agg((select json_agg(value) from json_each_text(row_to_json(zz_)))), '[]') from (%s\n) zz_"
                               % c["sql"].strip().rstrip(";")).stdout
        gold = json.loads(gold)
        if not same_rows(gold, second[i]["rows"], False):
            sys.exit("%s: the two answers differ" % i)
        q = (c.get("reworded") or w["question"]).strip()
        text = "%s\n\nReturn these columns: %s.%s Today is 31 May 2026." % (
            q, "; ".join("(%d) %s" % (n + 1, x) for n, x in enumerate(w["columns"])), FORMAT)
        out.append(dict(id=i, category=w["area"], question=text, ordered=bool(c.get("ordered")), dbname=w["db"],
                        schema=os.path.join(os.path.abspath(a.out), "schema_%s.json" % ("odoo" if w["db"] == "pilot_odoo" else "subscriptions")),
                        source=w["source"], source_id=w["source_id"], trap=bool(c["trap"]), mistake=kind(c["trap_why"]) if c["trap"] else None,
                        main=False, gold_rows=gold, gold_sql=c["sql"], wrong_sql=c.get("trap_sql")))
    rng, by = random.Random(SEED), {}
    for q in out:
        if q["trap"] and q["id"] not in DISPLAY_ONLY:
            by.setdefault(q["mistake"], []).append(q)
    for k in sorted(by):
        for q in (rng.sample(by[k], CAP) if len(by[k]) > CAP else by[k]):
            q["main"] = True
    with open(os.path.join(a.out, "pilot.jsonl"), "w") as f:
        for q in out:
            f.write(json.dumps(q, ensure_ascii=False) + "\n")
    print(len(out), "questions,", sum(q["trap"] for q in out), "traps,", sum(q["main"] for q in out), "in the main set",
          {k: sum(q["main"] for q in v) for k, v in by.items()})


if __name__ == "__main__":
    main()
