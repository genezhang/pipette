#!/usr/bin/env python3
"""V2 (docs/design/coverage_step.md §7): saved Pipette conversations, continued with today's compiler and then the review.

  python3 newq/review_run.py --questions Q.jsonl --saved RECORDS.jsonl --saved-arm A --out DIR --system DB=FILE [...] --catalog DB=FILE [...]
      --openai-base-url URL --model NAME [--text FILE] [conn flags]

  checks   the last program goes through `pipette run`. A refusal goes back to the model (at most --repairs times), and so does, once, an answer that
           looks as if nothing matched.
  both     the model gets the tool's own `review.text`, or --text FILE filled in the same way, and the reply is handled by the rules of §4.

With --ask-columns FILE, a corrected program that returns another number of columns than the first answer is asked about once more (README, "another
number of columns"): is it the answer, or does it only look something up?

With --marks DB=FILE and --checked CHECKS.jsonl (newq/covers.py, eval/newq/NOTE.md), only answers whose program leaves a marked choice unsaid are asked
about, with a note that says so. The conversation up to the second look is the saved one, so the note is the only difference.

With --tool-note and --checked the note is the tool's own: --catalog has the marked `choices`, and only answers whose review.text names one are asked about.

Writes DIR/checks.jsonl and DIR/both.jsonl, in the form of records.jsonl; `how` says what the review did. Resumable.
"""
import argparse, concurrent.futures as cf, json, os, random, re, sys, threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
import covers, pg_scratch, run_eval as R  # noqa: E402

EXEC = ["python3", "newq/pipette_exec.py"]
SHOWN = 8


def verdict(reply, stop):
    """§4's table, first match: 'unfinished', 'no change', or the new program."""
    if stop in ("length", "max_tokens"):
        return "unfinished", None
    if any(re.sub(r"[*`.\s]+", " ", line).strip().upper() == "NO CHANGE" for line in reply.split("\n")):
        return "no change", None
    if R._FENCE.search(reply):
        return "program", R.extract_query(reply)
    return "unfinished", None


def nothing(rows):
    return not rows or (len(rows) == 1 and all(v is None for v in rows[0]))


def judge(first, got):
    """What a new answer that ran does to the first one."""
    if (got.get("readings") or {}).get("verdict") == "differ":
        return "readings differ"
    if nothing(got["rows"]) and not nothing(first["rows"]):
        return "came back empty"
    return "same rows" if got["rows"] == first["rows"] else "other rows"


def filled(template, res):
    cell = lambda v: "NULL" if v is None else re.sub(r"[\r\n]", " ", str(v)[:60])
    n, shown = len(res["rows"]), res["rows"][:SHOWN]
    table = "" if not n else "%s:\n\n%s\n%s" % ("The rows" if n <= SHOWN else "The first %d" % SHOWN, " | ".join(res["columns"]), "\n".join(" | ".join(map(cell, r)) for r in shown))
    return template.replace("{{COUNT}}", "%d row%s" % (n, "" if n == 1 else "s")).replace("{{ROWS}}", table)


class Talk:
    def __init__(self, system, messages, backend, meta):
        self.system, self.messages, self.backend, self.meta, self.turns = system, list(messages), backend, meta, []

    def ask(self, text):
        self.messages.append({"role": "user", "content": text})
        r = self.backend.complete(self.system, self.messages, self.meta)
        self.messages.append({"role": "assistant", "content": r["text"]})
        self.turns.append(dict(asked=text, reply=r["text"], prompt_tokens=r.get("prompt_tokens"), completion_tokens=r.get("completion_tokens"),
                               model_seconds=r.get("seconds"), stop=r.get("stop_reason")))
        return r["text"], r.get("stop_reason")


def run(query, env):
    res = R.run_executor(EXEC, query, env)
    if res.get("executor_fault"):
        raise RuntimeError(res["diagnostic"])
    return res


def finish(rec, name, talk, query, res, **more):
    ok = res["status"] == "ok"
    last = dict(query=query, status="ok" if ok else "error")
    if ok:
        last.update(rows=res["rows"][:R.MAX_STORED_ROWS], row_count=len(res["rows"]), columns=res["columns"], notes=res.get("notes", []))
    else:
        last["diagnostic"] = res.get("diagnostic")
    return dict(id=rec["id"], arm=name, outcome="answered" if ok else "failed", steps=talk.turns if talk else [], turns=[last],
                same_query=query == rec["turns"][-1].get("query"), **more)


def review(talk, res, query, env, text):
    """One round (§4): the program and answer that stand, and what happened."""
    kind, new = verdict(*talk.ask(text))
    if kind != "program":
        return query, res, kind
    for left in (1, 0):
        got = run(new, env)
        if got["status"] == "ok":
            how = judge(res, got)
            return (new, got, how) if how in ("same rows", "other rows") else (query, res, how)
        if left:
            # The second reply is a program or it is not: NO CHANGE keeps the first answer too.
            kind, new = verdict(*talk.ask(R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", got["diagnostic"])))
            if kind != "program":
                break
    return query, res, "correction failed"


def columns(c):
    return "%d column%s (%s)" % (len(c), "" if len(c) == 1 else "s", ", ".join(c))


def which(talk, first, new, env, text):
    """Asked once when the numbers of columns differ. `first` and `new` are (program, answer); returns the pair that stands and what happened."""
    kind, prog = verdict(*talk.ask(text.replace("{{NEW}}", columns(new[1]["columns"])).replace("{{FIRST}}", columns(first[1]["columns"]))))
    for left in (1, 0):
        if kind != "program":
            return first, "asked: " + kind
        if prog.strip() == new[0].strip():
            return new, "asked: sent again"
        got = run(prog, env)
        if got["status"] == "ok":
            how = judge(first[1], got)
            return ((prog, got), "asked: another program") if how in ("same rows", "other rows") else (first, "asked: " + how)
        if left:
            kind, prog = verdict(*talk.ask(R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", got["diagnostic"])))
    return first, "asked: correction failed"


def work(q, rec, system, env, backend, a, template, ask=None):
    start = rec["turns"][-1]
    talk = Talk(system, rec["messages"] + [{"role": "assistant", "content": start["reply"]}], backend, dict(id=q["id"], turn=0, arm="checks"))
    query, nudged = start["query"], False
    for left in range(a.repairs, -1, -1):
        res = run(query, env)
        empty = res["status"] == "ok" and nothing(res["rows"])
        if res["status"] == "ok" and (nudged or not (empty or res.get("feedback"))) or not left:
            break
        if res["status"] == "ok":
            nudged = True
            query = R.extract_query(talk.ask(R.empty_feedback_text(res["rows"], empty, res.get("feedback")))[0])
        else:
            query = R.extract_query(talk.ask(R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", res["diagnostic"]))[0])
    checks = finish(rec, "checks", talk, query, res)
    if res["status"] != "ok" or not res.get("review"):
        return [checks, dict(checks, arm="both", steps=[], how="not asked")]
    talk2 = Talk(system, talk.messages, backend, dict(id=q["id"], turn=0, arm="both"))
    query2, res2, how = review(talk2, res, query, env, filled(template, res) if template else res["review"])
    if ask and how in ("same rows", "other rows") and len(res2["columns"]) != len(res["columns"]):
        (query2, res2), how = which(talk2, (query, res), (query2, res2), env, ask)
    return [checks, finish(rec, "both", talk2, query2, res2, how=how)]


def noted(q, rec, saved, system, env, backend, template, ask, marks):
    """The second look on a saved checks answer, with the note. None when the program has nothing unsaid."""
    query = saved["turns"][-1]["query"]
    if saved["outcome"] != "answered":
        return None
    added = covers.note(query, marks) if marks is not None else None
    if marks is not None and not added:
        return None
    msgs = rec["messages"] + [{"role": "assistant", "content": rec["turns"][-1]["reply"]}]
    for t in saved["steps"]:
        msgs += [{"role": "user", "content": t["asked"]}, {"role": "assistant", "content": t["reply"]}]
    res = run(query, env)
    if res["status"] != "ok" or res["rows"][:R.MAX_STORED_ROWS] != saved["turns"][-1]["rows"]:
        raise RuntimeError("the saved answer did not come back")
    if marks is None:                             # the note is in the tool's text already
        at = res["review"].find(covers.HEAD)
        if at < 0:
            return None
        added = res["review"][at:res["review"].index(covers.TAIL)] + covers.TAIL
        text = res["review"]
    else:
        text = covers.placed(filled(template, res) if template else res["review"], added)
    talk = Talk(system, msgs, backend, dict(id=q["id"], turn=0, arm="both"))
    first = res
    query2, res2, how = review(talk, res, query, env, text)
    if ask and how in ("same rows", "other rows") and len(res2["columns"]) != len(first["columns"]):
        (query2, res2), how = which(talk, (query, first), (query2, res2), env, ask)
    return [saved, finish(rec, "both", talk, query2, res2, how=how, note=added)]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for f in ("questions", "saved", "saved-arm", "out", "openai-base-url", "model"):
        ap.add_argument("--" + f, required=True)
    pair = lambda s: s.split("=", 1)
    ap.add_argument("--system", type=pair, nargs="+", required=True, help="the system prompt each database's saved run had")
    ap.add_argument("--catalog", type=pair, nargs="+", required=True)
    ap.add_argument("--text", help="another review text, with {{COUNT}} and {{ROWS}}")
    ap.add_argument("--ask-columns", help="the question for a corrected program with another number of columns, with {{NEW}} and {{FIRST}}")
    ap.add_argument("--marks", type=pair, nargs="+", default=[], help="per database, the choices a note names when a program leaves them unsaid")
    ap.add_argument("--tool-note", action="store_true", help="the note comes from the `choices` in --catalog")
    ap.add_argument("--checked", help="with --marks or --tool-note: the saved checks.jsonl to start from")
    ap.add_argument("--ids", default="")
    ap.add_argument("--repairs", type=int, default=3)
    ap.add_argument("--concurrency", type=int, default=2)
    ap.add_argument("--max-tokens", type=int, default=16000)
    ap.add_argument("--extra-body", default="{}")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    template = open(a.text).read() if a.text else None
    ask = open(a.ask_columns).read() if a.ask_columns else None
    system, catalog = {k: open(v).read() for k, v in a.system}, dict(a.catalog)
    env = dict(pg_scratch.conn_env(a), PIPETTE_EVAL_STATEMENT_TIMEOUT_MS="30000", PIPETTE_RUN_FLAGS="--observe-nulls --review")
    Q = {q["id"]: q for q in map(json.loads, open(a.questions, encoding="utf-8"))}
    S = {r["id"]: r for r in map(json.loads, open(a.saved, encoding="utf-8")) if r["arm"] == a.saved_arm}
    assert (bool(a.marks) != a.tool_note) == bool(a.checked), "--checked goes with either --marks or --tool-note"
    marks = {k: json.load(open(v)) for k, v in a.marks}
    checked = {r["id"]: r for r in map(json.loads, open(a.checked))} if a.checked else {}
    want = set(a.ids.split(",")) if a.ids else set(Q)
    if a.marks:
        want = {i for i in want if checked[i]["outcome"] == "answered" and covers.unstated(checked[i]["turns"][-1]["query"], marks.get(Q[i]["dbname"], []))}
    assert want <= set(S) and want <= set(Q), "questions without a saved answer: %d" % len(want - set(S))
    os.makedirs(a.out, exist_ok=True)
    paths = [os.path.join(a.out, n + ".jsonl") for n in ("checks", "both")]
    done = {r["id"] for r in map(json.loads, open(paths[1]))} if os.path.exists(paths[1]) else set()
    if os.path.exists(paths[0]):                  # a stop between the two lines
        keep = [x for x in open(paths[0]) if json.loads(x)["id"] in done]
        open(paths[0], "w").writelines(keep)
    todo = sorted(want - done)
    random.Random(1).shuffle(todo)
    backend = R.OpenAiCompatBackend(a.model, a.openai_base_url, a.max_tokens, 0.0, json.loads(a.extra_body))
    lock, faults = threading.Lock(), []

    def one(i):
        db = Q[i]["dbname"]
        try:
            e = dict(R.question_env(env, Q[i]), PIPETTE_CATALOG_FILE=catalog[db])
            out = noted(Q[i], S[i], checked[i], system[db], e, backend, template, ask, None if a.tool_note else marks[db]) if a.checked else work(Q[i], S[i], system[db], e, backend, a, template, ask)
        except (R.BackendError, RuntimeError) as e:
            with lock:
                faults.append(i)
            print("fault", type(e).__name__, str(e)[:120], file=sys.stderr)
            return
        if out is None:
            print(i, "says it all", flush=True)
            return
        with lock:
            for p, r in zip(paths, out):
                with open(p, "a") as f:
                    f.write(json.dumps(r) + "\n")
            print(i, out[1].get("how"), flush=True)

    with cf.ThreadPoolExecutor(a.concurrency) as pool:
        list(pool.map(one, todo))
    print("continued", len(todo) - len(faults), "faults", len(faults))
    sys.exit(bool(faults))


if __name__ == "__main__":
    main()
