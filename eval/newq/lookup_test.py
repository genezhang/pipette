#!/usr/bin/env python3
"""Saved second looks whose new program returns another number of columns than the first answer: ask once which one is the answer.

  python3 newq/lookup_test.py --base-url URL --out FILE RUN:ID [...]      (RUN is 1 or 2; practice set, V2's runs)
"""
import argparse, json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, HERE), sys.path.insert(1, os.path.join(HERE, ".."))
import pg_scratch, review_run as V, run_eval as R, score  # noqa: E402

TEXT = open(os.path.join(HERE, "..", "prompts", "other_columns.md")).read()
N, P = "/mnt/cargo-sd/pipette-bird/newq/practice/", "/mnt/cargo-sd/pipette-bird/pilot/"
load = lambda p, arm=None: {r["id"]: r for r in map(json.loads, open(p, encoding="utf-8")) if arm in (None, r.get("arm"))}


def columns(c):
    return "%d column%s (%s)" % (len(c), "" if len(c) == 1 else "s", ", ".join(c))


ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--base-url", required=True), ap.add_argument("--out", required=True), ap.add_argument("cases", nargs="+")
pg_scratch.add_conn_args(ap)
a = ap.parse_args()
Q = load(N + "questions.jsonl")
env = dict(pg_scratch.conn_env(a), PIPETTE_EVAL_STATEMENT_TIMEOUT_MS="30000", PIPETTE_RUN_FLAGS="--observe-nulls")
backend = R.OpenAiCompatBackend("qwen4-35b-base", a.base_url, 16000, 0.0, {"chat_template_kwargs": {"enable_thinking": True}})
for case in a.cases:
    run, i = case.split(":")
    saved = load(P + "results/q4t_p1_r%s/records.jsonl" % run, "pilot_p1")[i]
    checks, both = (load(N + "v2/r%s/%s.jsonl" % (run, n))[i] for n in ("checks", "both"))
    q, first, new = Q[i], checks["turns"][-1], both["turns"][-1]
    db = q["dbname"]
    msgs = saved["messages"] + [{"role": "assistant", "content": saved["turns"][-1]["reply"]}]
    for s in checks["steps"] + both["steps"]:
        msgs += [{"role": "user", "content": s["asked"]}, {"role": "assistant", "content": s["reply"]}]
    talk = V.Talk(open(N + "v2/system_%s.md" % db).read(), msgs, backend, dict(id=i, turn=0, arm="lookup"))
    kind, prog = V.verdict(*talk.ask(TEXT.replace("{{NEW}}", columns(new["columns"])).replace("{{FIRST}}", columns(first["columns"]))))
    final, how = first, kind
    if kind == "program":
        cat = {"pilot_odoo": "odoo", "pilot_subs": "subscriptions"}[db]
        got = V.run(prog, dict(R.question_env(env, q), PIPETTE_CATALOG_FILE=P + "catalogs/%s.text.json" % cat))
        how = "sent again" if prog.strip() == new["query"].strip() else "another program"
        if got["status"] == "ok":
            final = dict(query=prog, status="ok", rows=got["rows"], row_count=len(got["rows"]), columns=got["columns"])
        else:
            how += ", refused"
    out = lambda t: score.outcome(q, dict(outcome="answered", turns=[t]))
    line = dict(id=i, run=run, first=out(first), look=out(new), final=out(final), how=how, steps=talk.turns)
    with open(a.out, "a") as f:
        f.write(json.dumps(line) + "\n")
    print(i, run, "first", line["first"], "| second look", line["look"], "| after the question", line["final"], "|", how, talk.turns[-1]["completion_tokens"], flush=True)
