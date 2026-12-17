#!/usr/bin/env python3
"""Check the fixture and both question sets against a real PostgreSQL.

    python3 verify_gold.py --scratch DIR      # start a throwaway cluster in DIR, load, verify, stop
    python3 verify_gold.py --host H --port P --dbname D [--load]   # use a running server

What is asserted:

fixture
  * schema.json agrees with the loaded catalog (tables, columns, nullability);
  * every low-cardinality text column only holds its documented legal values.
every question
  * required fields are present, ids are unique;
  * gold_sql runs, twice, with the same result (as a list when `ordered`, else as a multiset);
  * the gold result is non-empty, unless the question sets `expect_empty`;
  * an `ordered` gold result has no two identical rows (a weak check that the order is total).
every trap
  * gold_sql_alt (an independently written second formulation) agrees with gold_sql;
  * wrong_sql runs without error and its result DIFFERS from gold on this fixture.
suite
  * at least 40 traps and 40 ordinary questions; no trap category has more than 4 questions.

Exit status 0 only if every check passes.
"""
import argparse
import json
import os
import sys
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "executors"))
import pg_scratch            # noqa: E402
import scoring               # noqa: E402
import sql_psql              # noqa: E402

REQUIRED = ("id", "question", "gold_sql", "ordered", "category")
TRAP_REQUIRED = ("trap", "wrong_sql", "gold_sql_alt")


def load_questions(name):
    path = os.path.join(HERE, "questions", name + ".jsonl")
    with open(path) as f:
        return [json.loads(l) for l in f if l.strip()]


class Report:
    def __init__(self):
        self.fail = []
        self.checks = 0

    def check(self, ok, where, msg):
        self.checks += 1
        if not ok:
            self.fail.append("%s: %s" % (where, msg))
        return ok


def check_fixture(env, rep):
    with open(os.path.join(HERE, "fixture", "schema.json")) as f:
        schema = json.load(f)
    r = sql_psql.run("select table_name, column_name, is_nullable from information_schema.columns "
                     "where table_schema = 'public'", env)
    if r["status"] != "ok":
        rep.check(False, "fixture", "cannot read the catalog: " + r["diagnostic"])
        return {}
    actual = {(t, c): n == "YES" for t, c, n in r["rows"]}
    declared = {}
    counts = {}
    for t in schema["tables"]:
        for c in t["columns"]:
            declared[(t["name"], c["name"])] = c["nullable"]
            if "values" in c:
                q = sql_psql.run("select distinct %s from %s where %s is not null"
                                 % (c["name"], t["name"], c["name"]), env)
                seen = {row[0] for row in q.get("rows", [])}
                rep.check(q["status"] == "ok" and seen <= set(c["values"]),
                          "fixture", "%s.%s holds undocumented values %s"
                          % (t["name"], c["name"], sorted(seen - set(c["values"]))))
        q = sql_psql.run("select count(*) from %s" % t["name"], env)
        counts[t["name"]] = int(q["rows"][0][0]) if q["status"] == "ok" else -1
        rep.check(counts[t["name"]] > 0, "fixture", "table %s is empty or missing" % t["name"])
    rep.check(actual == declared, "fixture",
              "schema.json and the loaded catalog disagree on %s"
              % sorted(set(actual.items()) ^ set(declared.items()))[:6])
    return counts


def run_ok(sql, env, rep, where, what):
    r = sql_psql.run(sql, env)
    if not rep.check(r["status"] == "ok", where, "%s failed: %s" % (what, r.get("diagnostic"))):
        return None
    return r["rows"]


def check_question(q, is_trap, env, rep):
    where = q.get("id", "?")
    for k in REQUIRED + (TRAP_REQUIRED if is_trap else ()):
        if not rep.check(k in q and q[k] not in ("", None), where, "missing field %r" % k):
            return {}
    ordered = q["ordered"]
    gold = run_ok(q["gold_sql"], env, rep, where, "gold_sql")
    if gold is None:
        return {}
    again = run_ok(q["gold_sql"], env, rep, where, "gold_sql (second run)")
    if again is not None:
        rep.check(scoring.compare(gold, again, ordered)[0], where, "gold_sql is not deterministic")
    if q.get("expect_empty"):
        rep.check(len(gold) == 0, where, "expect_empty is set but gold returned %d rows" % len(gold))
    else:
        rep.check(len(gold) > 0, where, "gold result is empty")
    if ordered:
        rep.check(len(set(map(tuple, gold))) == len(gold), where,
                  "ordered gold result has identical rows, so its order cannot be total")
    out = {"rows": len(gold)}
    if is_trap:
        alt = run_ok(q["gold_sql_alt"], env, rep, where, "gold_sql_alt")
        if alt is not None:
            same, why = scoring.compare(gold, alt, ordered)
            out["alt_agrees"] = same
            rep.check(same, where, "gold_sql and gold_sql_alt disagree (%s)" % why)
        wrong = run_ok(q["wrong_sql"], env, rep, where, "wrong_sql")
        if wrong is not None:
            same, _ = scoring.compare(gold, wrong, ordered)
            out["wrong_differs"] = not same
            rep.check(not same, where, "wrong_sql gives the SAME result as gold: the trap does not bite")
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    pg_scratch.add_conn_args(ap)
    ap.add_argument("--load", action="store_true", help="(re)load the fixture first; implied by --scratch")
    ap.add_argument("--keep", action="store_true", help="with --scratch: leave the cluster running")
    ap.add_argument("--only", help="comma-separated question ids to check")
    ap.add_argument("-v", "--verbose", action="store_true")
    a = ap.parse_args()
    if a.scratch:
        pg_scratch.start(a.scratch, int(a.port or pg_scratch.DEFAULT_PORT))
    env = pg_scratch.conn_env(a)
    rep = Report()
    try:
        if a.scratch or a.load:
            pg_scratch.load_fixture(env)
        print("database:", pg_scratch.describe(env))
        counts = check_fixture(env, rep)
        print("fixture: %d tables, %d rows  (%s)" % (
            len(counts), sum(counts.values()), ", ".join("%s %d" % kv for kv in counts.items())))
        seen_ids = set()
        only = set(a.only.split(",")) if a.only else None
        for name, is_trap in (("traps", True), ("ordinary", False)):
            qs = load_questions(name)
            n_ok = alt_ok = wrong_ok = 0
            for q in qs:
                if only and q.get("id") not in only:
                    continue
                before = len(rep.fail)
                rep.check(q.get("id") not in seen_ids, q.get("id", "?"), "duplicate id")
                seen_ids.add(q.get("id"))
                res = check_question(q, is_trap, env, rep)
                n_ok += len(rep.fail) == before
                alt_ok += bool(res.get("alt_agrees"))
                wrong_ok += bool(res.get("wrong_differs"))
                if a.verbose:
                    print("  %-28s %s rows=%s" % (q.get("id"), "ok  " if len(rep.fail) == before else "FAIL",
                                                  res.get("rows")))
            cats = Counter(q.get("category") for q in qs)
            line = "%s: %d questions, %d pass all checks, %d categories" % (name, len(qs), n_ok, len(cats))
            if is_trap:
                line += "; gold==alt %d/%d; wrong differs from gold %d/%d" % (alt_ok, len(qs), wrong_ok, len(qs))
                if not only:
                    over = {c: n for c, n in cats.items() if n > 4}
                    rep.check(not over, "traps", "categories with more than 4 questions: %s" % over)
            print(line)
            if not only:
                rep.check(len(qs) >= 40, name, "only %d questions (need 40)" % len(qs))
    finally:
        if a.scratch and not a.keep:
            pg_scratch.stop(a.scratch)
    print("checks run: %d, failed: %d" % (rep.checks, len(rep.fail)))
    for f in rep.fail:
        print("FAIL", f)
    print("verify_gold: %s" % ("PASS" if not rep.fail else "FAIL"))
    return 0 if not rep.fail else 1


if __name__ == "__main__":
    sys.exit(main())
