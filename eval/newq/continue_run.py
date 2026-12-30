#!/usr/bin/env python3
"""Continue saved SQL conversations with the checks and then the coverage step (docs/design/new_questions.md).

  python3 newq/continue_run.py --arm ARM.json --questions Q.jsonl --saved RECORDS.jsonl --out DIR --openai-base-url URL --model NAME [conn flags]

The saved run is the version without steps. Each of its answers is taken up where it ended, so all three versions share the first answer:

  checks   the last query goes through `pipette run --lang sql`. A refusal, or an answer that looks as if nothing matched, goes back to the model.
  both     the answer of `checks` is shown to the model with the question's requirements to go through (prompts/coverage.md). A changed query
           goes through the checks too. If it is refused, it may be mended once; if that fails too, the earlier answer stands.

With --marks and --checked (newq/NOTE_SQL.md) only the answers of an earlier run whose query leaves a marked choice unsaid are taken up again. The checks'
conversation is rebuilt from that run's replies, without asking the model, and the coverage step says what the answer covers (newq/choices_sql.py).

An answer that failed in the saved run stays failed. Writes DIR/checks.jsonl and DIR/both.jsonl, in the form of records.jsonl. Resumable.
"""
import argparse, concurrent.futures as cf, json, os, random, re, sys, threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
import pg_scratch, run_eval as R  # noqa: E402

CHECKS = ["python3", "executors/pipette_run.py"]
SHOWN = 8


def cell(v):
    return "NULL" if v is None else str(v)[:60]


def coverage_text(res, added=None):
    rows = res["rows"]
    head = "\n".join(" | ".join(cell(v) for v in r) for r in rows[:SHOWN])
    count = "%d row%s" % (len(rows), "" if len(rows) == 1 else "s")
    shown = "" if not rows else "%s:\n\n%s\n%s" % ("The rows" if len(rows) <= SHOWN else "The first %d" % SHOWN, " | ".join(res["columns"]), head)
    text = COVER
    if added:                                     # between the rows and what to go through
        at = "\n1. Go through the question"
        assert text.count(at) == 1, "another coverage text"
        text = text.replace(at, "\n" + added.replace("{{", "{ {") + "\n" + at)
    return text.replace("{{COUNT}}", count).replace("{{ROWS}}", shown)


class Replay:
    """The saved replies of an earlier run's checks, in order."""
    def __init__(self, steps):
        self.steps = list(steps)

    def complete(self, system, messages, meta):
        t = self.steps.pop(0)
        return dict(text=t["reply"], prompt_tokens=t["prompt_tokens"], completion_tokens=t["completion_tokens"], seconds=t["model_seconds"], stop_reason=t["stop"])


class Talk:
    def __init__(self, system, messages, backend, meta):
        self.system, self.messages, self.backend, self.meta, self.turns = system, list(messages), backend, meta, []

    def ask(self, text):
        self.messages.append({"role": "user", "content": text})
        r = self.backend.complete(self.system, self.messages, self.meta)
        self.messages.append({"role": "assistant", "content": r["text"]})
        self.turns.append(dict(reply=r["text"], prompt_tokens=r.get("prompt_tokens"), completion_tokens=r.get("completion_tokens"),
                               model_seconds=r.get("seconds"), stop=r.get("stop_reason")))
        return r["text"]


def finish(rec, name, talk, query, res):
    ok = res is not None and res["status"] == "ok"
    last = dict(query=query, status="ok" if ok else "error")
    if ok:
        last.update(rows=res["rows"][:R.MAX_STORED_ROWS], row_count=len(res["rows"]), columns=res["columns"], notes=res.get("notes", []))
    else:
        last["diagnostic"] = (res or {}).get("diagnostic")
    return dict(id=rec["id"], arm=name, outcome="answered" if ok else "failed", steps=talk.turns if talk else [], turns=[last],
                same_query=query == rec["turns"][-1].get("query"))


def work(q, rec, system, env, backend, a, earlier=None, hit=None):
    start = rec["turns"][-1]
    if start.get("status") != "ok":
        return [finish(rec, n, None, start.get("query"), None) for n in ("checks", "both")]
    replay = Replay(earlier["steps"]) if earlier else None
    talk = Talk(system, rec["messages"] + [{"role": "assistant", "content": start["reply"]}], replay or backend, dict(id=q["id"], turn=0, arm="checks"))
    query, nudged, first = start["query"], False, None
    for left in range(a.repairs, -1, -1):
        res = R.run_executor(CHECKS, query, env)
        first = first or dict(status=res["status"], text=res.get("diagnostic") or res.get("feedback"))
        if res.get("executor_fault"):
            raise RuntimeError(res["diagnostic"])
        rows = res.get("rows") or []
        nothing = res["status"] == "ok" and (not rows or (len(rows) == 1 and all(v is None for v in rows[0])))
        if res["status"] == "ok" and not ((nothing or res.get("feedback")) and not nudged):
            break
        if not left:
            break
        if res["status"] == "ok":
            nudged = True
            query = R.extract_query(talk.ask(R.empty_feedback_text(rows, nothing, res.get("feedback"))))
        else:
            query = R.extract_query(talk.ask(R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", res["diagnostic"])))
    checks = dict(finish(rec, "checks", talk, query, res), first_check=first)
    if earlier and (replay.steps or query != earlier["turns"][-1]["query"] or res["status"] != earlier["turns"][-1]["status"]):
        raise RuntimeError("the checks did not replay as saved")
    if res["status"] != "ok":
        return [checks, dict(checks, arm="both")]
    talk2 = Talk(system, talk.messages, backend, dict(id=q["id"], turn=0, arm="both"))
    reply = talk2.ask(coverage_text(res, C.note(hit) if hit else None))
    best, bestq, how = res, query, "no change"
    for left in (1, 0):
        if not R._FENCE.search(reply):
            how = how if re.search(r"NO CHANGE", reply) or how != "no change" else "no verdict"
            break
        new = R.extract_query(reply)
        got = R.run_executor(CHECKS, new, env)
        if got.get("executor_fault"):
            raise RuntimeError(got["diagnostic"])
        if got["status"] == "ok":
            best, bestq, how = got, new, "changed"
            break
        how = "change refused"
        if left:
            reply = talk2.ask(R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", got["diagnostic"]))
    out = dict(finish(rec, "both", talk2, bestq, best), how=how)
    return [checks, dict(out, marks=[m["name"] for m in hit]) if hit else out]


ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
for f in ("arm", "questions", "saved", "out", "openai-base-url", "model"):
    ap.add_argument("--" + f, required=True)
ap.add_argument("--saved-arm", default=None)
ap.add_argument("--coverage", default=os.path.join(HERE, "..", "prompts", "coverage.md"))
ap.add_argument("--checked", help="checks.jsonl of an earlier run: rebuild its conversations and ask only about answers that get a note")
ap.add_argument("--marks", help="the marked choices, JSON")
ap.add_argument("--marks-db", help="the database they are for")
ap.add_argument("--marks-schema", help="its columns, JSON {table: {column: type}}")
ap.add_argument("--ids", default="", help="only these questions")
ap.add_argument("--repairs", type=int, default=3)
ap.add_argument("--concurrency", type=int, default=2)
ap.add_argument("--max-tokens", type=int, default=16000)
ap.add_argument("--extra-body", default="{}")
ap.add_argument("--verbose", action="store_true", help="name each question as it ends (not for a closed set)")
pg_scratch.add_conn_args(ap)
a = ap.parse_args()
with open(a.coverage) as f:
    COVER = f.read()
arm = R.load_arm(a.arm)
env = dict(pg_scratch.conn_env(a), PIPETTE_EVAL_STATEMENT_TIMEOUT_MS="30000", PIPETTE_RUN_FLAGS="--lang sql --observe-nulls --probe-timeout-ms 30000")
Q = {q["id"]: q for q in map(json.loads, open(a.questions, encoding="utf-8"))}
S = {r["id"]: r for r in map(json.loads, open(a.saved, encoding="utf-8")) if a.saved_arm in (None, r["arm"])}
want = set(a.ids.split(",")) if a.ids else set(Q)
assert bool(a.checked) == bool(a.marks) == bool(a.marks_db) == bool(a.marks_schema), "--checked, --marks, --marks-db and --marks-schema go together"
E, HIT = {}, {}
if a.checked:
    import choices_sql as C
    marks, columns = json.load(open(a.marks)), json.load(open(a.marks_schema))
    E = {r["id"]: r for r in map(json.loads, open(a.checked, encoding="utf-8"))}
    HIT = {i: C.unstated(r["turns"][-1]["query"], marks, columns) for i, r in E.items() if Q[i]["dbname"] == a.marks_db and r["turns"][-1]["status"] == "ok"}
    want = {i for i in want if HIT.get(i)}
assert want <= set(S) and want <= set(Q), "questions without a saved answer: %d" % len(want - set(S))
os.makedirs(a.out, exist_ok=True)
paths = [os.path.join(a.out, n + ".jsonl") for n in ("checks", "both")]
done = {r["id"] for r in map(json.loads, open(paths[1]))} if os.path.exists(paths[1]) else set()
if os.path.exists(paths[0]):                      # a stop between the two lines
    keep = [x for x in open(paths[0]) if json.loads(x)["id"] in done]
    open(paths[0], "w").writelines(keep)
todo = sorted(want - done)
random.Random(1).shuffle(todo)
backend = R.OpenAiCompatBackend(a.model, a.openai_base_url, a.max_tokens, 0.0, json.loads(a.extra_body))
lock, faults = threading.Lock(), 0


def one(i):
    global faults
    try:
        out = work(Q[i], S[i], arm.system_prompt(R.schema_path(Q[i])), R.question_env(env, Q[i]), backend, a, E.get(i), HIT.get(i))
    except (R.BackendError, RuntimeError) as e:
        with lock:
            faults += 1
        print("fault", type(e).__name__, str(e)[:120] if a.verbose else "", file=sys.stderr)
        return
    with lock:
        for p, r in zip(paths, out):
            with open(p, "a") as f:
                f.write(json.dumps(r) + "\n")
        if a.verbose:
            print(i, out[1].get("how"), flush=True)


with cf.ThreadPoolExecutor(a.concurrency) as pool:
    list(pool.map(one, todo))
print("continued", len(todo) - faults, "faults", faults)
sys.exit(bool(faults))
