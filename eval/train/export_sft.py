#!/usr/bin/env python3
"""Training examples for the small-model arms, from a teacher's run records.

    python3 -I train/export_sft.py --questions bird/train/questions.jsonl bird/coverage/questions.jsonl \\
        --sql-records RUN1/records.jsonl RUN2/records.jsonl --pipette-records RUN1/records.jsonl RUN2/records.jsonl --out DIR

Records are read by arm (sql_checks, pipette_conv), so one run file holding both arms can be given to both.

The teacher answered every training question twice: in SQL under the checks (arm sql_checks) and in
Pipette (arm pipette_conv), with repair turns. A question is used only when BOTH answers ended
correct, so the arms train on the same questions and differ only in language (and, for S1 vs S2,
in the checks). Written to DIR:

  s1.jsonl  SQL, one turn: the question, then the teacher's final (correct) query.
  s2.jsonl  s1's examples, plus, for questions the teacher answered only after a repair, the whole
            conversation with the checks' diagnostics, loss on the final answer only.
  p1.jsonl  as s2, in Pipette.
  report.json  counts.

Self-generated records (--sql-self, --pipette-self: the trained small models' own runs on the training
questions, arms trained_sql and trained_pipette, any number of samples) add two things, each language
from its own model:
  - a question the teacher got wrong in a language becomes usable when a self sample got it right
    (that sample's final query is the target); the both-languages rule still holds, so the arms keep
    training on the same questions;
  - a repair example for each distinct program the model wrote that the executor refused: the
    question, that program, the repair prompt with its diagnostic, then the correct target (the
    teacher's when there is one), loss on the target only. This teaches recovery from the model's own
    errors, which it rarely managed (it mostly resubmitted the same program).

Each assistant turn is reduced to its fenced query, so the model learns the query, not the teacher's
commentary. The system prompt is the trained arms' (prompts/trained_*.md) with the question's schema,
so training and evaluation see the same prompt. Derived from BIRD (CC BY-SA 4.0): not committed.
"""
import argparse
import json
import os
import random
import sys
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
HARNESS = os.path.dirname(HERE)
sys.path.insert(0, HARNESS)
import run_eval      # noqa: E402

OK = ("correct_first_try", "correct_after_repair")


def records(path):
    out = {}
    for line in open(path):
        r = json.loads(line)
        if r.get("outcome") != "harness_error":
            out[r["id"]] = r                 # a later record (a --resume rerun) wins
    return out


def records_of(path, arm):
    """records(path), keeping one arm (a run with several arms writes them to one file)."""
    out = {}
    for line in open(path):
        r = json.loads(line)
        if r.get("arm") == arm and r.get("outcome") != "harness_error":
            out[r["id"]] = r
    return out


def fenced(lang, query):
    return "```%s\n%s\n```" % (lang, query.strip())


def conversation(rec, lang):
    """The teacher's conversation with every assistant turn reduced to its query; None if unusable."""
    turns = [t for t in rec["turns"] if "backend_error" not in t]
    msgs = rec.get("messages")
    if not turns or msgs is None:
        return None
    out = []
    ti = 0
    for m in msgs:
        if m["role"] == "assistant":
            q = turns[ti].get("query")
            if not q:
                return None
            out.append({"role": "assistant", "content": fenced(lang, q)})
            ti += 1
        else:
            out.append({"role": "user", "content": m["content"]})
    final = turns[-1].get("query")
    if not final or ti != len(turns) - 1:
        return None
    out.append({"role": "assistant", "content": fenced(lang, final)})
    return out


def self_samples(paths, arm):
    """{question id: [record, ...]} over several self-generated runs (one record per run and question)."""
    out = {}
    for path in paths:
        for r in records_of(path, arm).values():
            out.setdefault(r["id"], []).append(r)
    return out


def self_target(samples, lang):
    """The final query of the first correct self sample, as an assistant message; None if none is."""
    for r in samples:
        if r["outcome"] in OK:
            done = [t for t in r["turns"] if "backend_error" not in t]
            if done and done[-1].get("query"):
                return {"role": "assistant", "content": fenced(lang, done[-1]["query"])}
    return None


def self_errors(samples, lang):
    """Distinct (program, diagnostic) pairs the executor refused, in the order the samples wrote them.
    A refusal caused by the harness (a timeout, an executor fault) is not the model's error."""
    seen, out = set(), []
    for r in samples:
        for t in r["turns"]:
            if t.get("status") != "error" or t.get("executor_fault") or not t.get("query"):
                continue
            if "statement timeout" in (t.get("diagnostic") or ""):
                continue
            key = " ".join(t["query"].split())
            if key not in seen:
                seen.add(key)
                out.append((fenced(lang, t["query"]), t["diagnostic"]))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--questions", required=True, nargs="+")
    ap.add_argument("--sql-records", required=True, nargs="+")
    ap.add_argument("--pipette-records", required=True, nargs="+")
    ap.add_argument("--out", required=True)
    ap.add_argument("--sql-self", nargs="*", default=[])
    ap.add_argument("--pipette-self", nargs="*", default=[])
    ap.add_argument("--max-self-repairs", type=int, default=2,
                    help="at most this many self-repair examples per question and language")
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    qs = {}
    for path in a.questions:
        for line in open(path):
            if line.strip():
                q = json.loads(line)
                if q["id"] in qs:
                    raise SystemExit("question id %s appears twice" % q["id"])
                qs[q["id"]] = q
    sql, pip = {}, {}
    for path in a.sql_records:
        sql.update(records_of(path, "sql_checks"))
    for path in a.pipette_records:
        pip.update(records_of(path, "pipette_conv"))
    arms = {"sql": run_eval.load_arm("trained_sql"), "pipette": run_eval.load_arm("trained_pipette")}
    selfs = {"sql": self_samples(a.sql_self, "trained_sql"),
             "pipette": self_samples(a.pipette_self, "trained_pipette")}
    out = {"s1": [], "s2": [], "p1": []}
    why = Counter()
    for qid, q in qs.items():
        s, p = sql.get(qid), pip.get(qid)
        cs = conversation(s, "sql") if s and s["outcome"] in OK else None
        cp = conversation(p, "pipette") if p and p["outcome"] in OK else None
        # a language the teacher missed: a correct self sample supplies the target
        ts = cs[-1] if cs else self_target(selfs["sql"].get(qid, []), "sql")
        tp = cp[-1] if cp else self_target(selfs["pipette"].get(qid, []), "pipette")
        if ts is None or tp is None:
            why["no correct answer in both languages"] += 1
            continue
        if not cs or not cp:
            why["usable through a self sample"] += 1
        schema = run_eval.schema_path(q)
        sys_sql = arms["sql"].system_prompt(schema)
        sys_pip = arms["pipette"].system_prompt(schema)
        first = {"role": "user", "content": "Question: " + q["question"]}
        out["s1"].append({"id": qid, "messages": [{"role": "system", "content": sys_sql}, first, ts]})
        out["s2"].append({"id": qid, "messages": [{"role": "system", "content": sys_sql}, first, ts]})
        out["p1"].append({"id": qid, "messages": [{"role": "system", "content": sys_pip}, first, tp]})
        for key, conv, sysp in (("s2", cs, sys_sql), ("p1", cp, sys_pip)):
            if conv and len(conv) > 2:   # answered after a repair: teach the repair, not the first try
                msgs = [{"role": "system", "content": sysp}] + conv
                skip = [i for i, m in enumerate(msgs) if m["role"] == "assistant"][:-1]
                out[key].append({"id": qid + "#repair", "messages": msgs, "skip_turns": skip})
        for keys, lang, sysp, target in ((("s1", "s2"), "sql", sys_sql, ts), (("p1",), "pipette", sys_pip, tp)):
            for n, (bad, diag) in enumerate(self_errors(selfs[lang].get(qid, []), lang)[:a.max_self_repairs]):
                msgs = [{"role": "system", "content": sysp}, first, {"role": "assistant", "content": bad},
                        {"role": "user", "content": arms[lang].repair.replace("{{DIAGNOSTIC}}", diag)}, target]
                for key in keys:
                    out[key].append({"id": "%s#self%d" % (qid, n), "messages": msgs, "skip_turns": [2]})
                why["self repair (%s)" % lang] += 1
        why["used"] += 1
    os.makedirs(a.out, exist_ok=True)
    rnd = random.Random(a.seed)
    report = {"questions": len(qs), "outcome": dict(why)}
    for k, rows in out.items():
        rnd.shuffle(rows)
        with open(os.path.join(a.out, k + ".jsonl"), "w") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        report[k] = {"examples": len(rows), "repair_examples": sum(1 for r in rows if "skip_turns" in r)}
    with open(os.path.join(a.out, "report.json"), "w") as f:
        json.dump(report, f, indent=1)
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
