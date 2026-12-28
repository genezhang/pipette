#!/usr/bin/env python3
"""Ask dialogs step by step (docs/design/dialog.md §4).

  python3 dialog/run.py --mode once|own|correct|review --lang sql|pipette --dialogs D.json --out FILE.jsonl --openai-base-url URL --model NAME [conn flags]

  once      the last step's full meaning as one question, for the plain dialogs only
  own       every step after the model's own earlier queries and the first rows of their answers
  correct   every step after correct earlier queries and their answers (`ref` of each step: {"sql": .., "pipette": .., "columns": .., "rows": ..})

  review    as `own`, but every answer gets a second look (prompts/dialog_review.md, SQL only), and the later steps go on from what that left. It starts
            from a run of `own` (--saved): a step whose history is still the same takes the saved answer, so the two differ only by the second look

Both languages get the same catalog, the runner's checks and up to three repairs; repairs are not part of the history. One line per answer:
{id, step, mode, lang, outcome, query, columns, rows, turns, messages}. Resumable. Right or wrong is decided by dialog/score_dialogs.py.
"""
import argparse, concurrent.futures as cf, json, os, re, subprocess, sys, threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
import pg_scratch, run_eval as R  # noqa: E402

SHOWN = 8
FLAGS = {"sql": "--lang sql --observe-nulls --probe-timeout-ms 30000", "pipette": "--observe-nulls --probe-timeout-ms 30000"}
ARM = {"sql": "pilot/arms/s2.json", "pipette": "pilot/arms/p1.json"}
EXEC = ["python3", "pilot/catalog_arm.py", "run", "text"]


def cell(v):
    return "NULL" if v is None else str(v)[:60]


def table(columns, rows):
    """An answer as the person saw it: the first rows and how many there are."""
    count = "%d row%s" % (len(rows), "" if len(rows) == 1 else "s")
    if not rows:
        return "It returned 0 rows."
    head = "\n".join(" | ".join(cell(v) for v in r) for r in rows[:SHOWN])
    return "It returned %s. %s:\n\n%s\n%s" % (count, "The rows" if len(rows) <= SHOWN else "The first %d" % SHOWN, " | ".join(columns), head)


def history(steps, answers, lang):
    """Messages for the steps so far. answers[i] is (query, columns, rows), or (query, None, None) after a failed step."""
    msgs, shown = [], ""
    for n, s in enumerate(steps, 1):
        msgs.append({"role": "user", "content": shown + "Question: " + s["say"]})
        if n <= len(answers):
            q, cols, rows = answers[n - 1]
            msgs.append({"role": "assistant", "content": "```%s\n%s\n```" % (lang, q.strip())})
            shown = (table(cols, rows) if cols is not None else "It could not be run, so there was no answer.") + "\n\n"
    return msgs


def alive(env):
    """Is the database there? An error while it is away is not the model's."""
    return subprocess.run(["psql", "-X", "-Atc", "select 1"], env=env, capture_output=True, timeout=60).returncode == 0


def ask(system, messages, backend, env, meta, repairs):
    """One question with the checks, one note on an answer that looks empty, and repairs."""
    messages, turns, nudged = list(messages), [], False
    for left in range(repairs, -1, -1):
        r = backend.complete(system, messages, dict(meta, turn=len(turns) + 1))
        query = R.extract_query(r["text"])
        res = R.run_executor(EXEC, query, env)
        if res.get("executor_fault"):
            raise RuntimeError(res["diagnostic"])
        if res["status"] != "ok" and not alive(env):
            raise RuntimeError("no database")
        rows = res.get("rows") or []
        turns.append(dict(reply=r["text"], query=query, status=res["status"], diagnostic=res.get("diagnostic"), notes=res.get("notes"),
                          prompt_tokens=r.get("prompt_tokens"), completion_tokens=r.get("completion_tokens"), model_seconds=r.get("seconds"), stop=r.get("stop_reason")))
        ok = res["status"] == "ok"
        nothing = ok and (not rows or (len(rows) == 1 and all(v is None for v in rows[0])))
        back = ok and (nothing or res.get("feedback")) and not nudged
        if (ok and not back) or not left:
            break
        nudged = nudged or ok
        text = R.empty_feedback_text(rows, nothing, res.get("feedback")) if ok else R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", res["diagnostic"])
        messages += [{"role": "assistant", "content": r["text"]}, {"role": "user", "content": text}]
    return dict(outcome="answered" if ok else "failed", query=query, columns=res.get("columns") if ok else None, rows=rows if ok else None, turns=turns)


def bare(rows):
    return not rows or (len(rows) == 1 and all(v is None for v in rows[0]))


def look(system, messages, first, cover, backend, env, meta):
    """The second look at an answer, read by the rules for hosts (docs/design/coverage_step.md §4). The first answer stands if the reply was cut off, has the
    line NO CHANGE, holds no query, if its query is refused twice, or if it returns nothing where the first answer had something."""
    if first["outcome"] != "answered":
        return dict(first, how="no answer to check", looks=[])
    shown = table(first["columns"], first["rows"])[len("It returned "):]
    count, _, rows = shown.partition(". ") if first["rows"] else ("0 rows", "", "")
    messages = messages + [{"role": "assistant", "content": first["turns"][-1]["reply"]},
                           {"role": "user", "content": cover.replace("{{COUNT}}", count).replace("{{ROWS}}", rows)}]
    looks, best, how = [], {}, "no change"
    for left in (1, 0):
        r = backend.complete(system, messages, dict(meta, turn=100 + len(looks)))
        looks.append(dict(reply=r["text"], prompt_tokens=r.get("prompt_tokens"), completion_tokens=r.get("completion_tokens"), model_seconds=r.get("seconds"), stop=r.get("stop_reason")))
        said = re.search(r"^\W*NO CHANGE\W*$", r["text"], re.M)
        if r.get("stop_reason") in ("length", "max_tokens") or said or not R._FENCE.search(r["text"]):
            how = how if left == 0 else "no change" if said else "no verdict"
            break
        query = R.extract_query(r["text"])
        res = R.run_executor(EXEC, query, env)
        if res.get("executor_fault"):
            raise RuntimeError(res["diagnostic"])
        if res["status"] != "ok" and not alive(env):
            raise RuntimeError("no database")
        looks[-1].update(query=query, status=res["status"], diagnostic=res.get("diagnostic"))
        if res["status"] == "ok":
            rows = res.get("rows") or []
            if bare(rows) and not bare(first["rows"]):
                how = "came back empty"
            else:
                best, how = dict(query=query, columns=res.get("columns"), rows=rows), "changed"
            break
        how = "change refused"
        messages = messages + [{"role": "assistant", "content": r["text"]}, {"role": "user", "content": R.DEFAULT_REPAIR.replace("{{DIAGNOSTIC}}", res["diagnostic"])}]
    return dict(first, **best, how=how, looks=looks, first={k: first[k] for k in ("query", "columns", "rows")})


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--mode", choices=("once", "own", "correct", "review"), required=True)
    ap.add_argument("--lang", choices=("sql", "pipette"), required=True)
    for f in ("dialogs", "schemas", "out", "openai-base-url", "model"):
        ap.add_argument("--" + f, required=True)
    ap.add_argument("--ids", default="", help="only these dialogs")
    ap.add_argument("--saved", help="for review: the run of `own` it starts from")
    ap.add_argument("--repairs", type=int, default=3)
    ap.add_argument("--concurrency", type=int, default=2)
    ap.add_argument("--max-tokens", type=int, default=16000)
    ap.add_argument("--extra-body", default="{}")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args()
    base = dict(pg_scratch.conn_env(a), PIPETTE_EVAL_STATEMENT_TIMEOUT_MS="30000", PIPETTE_RUN_FLAGS=FLAGS[a.lang])
    arm, D = R.load_arm(ARM[a.lang]), json.load(open(a.dialogs, encoding="utf-8"))
    extra = open(os.path.join(HERE, "..", "prompts", "dialog.md")).read().replace("{{LANG}}", {"sql": "SQL query", "pipette": "Pipette program"}[a.lang])
    if a.ids:
        D = [d for d in D if d["id"] in a.ids.split(",")]
    if a.mode == "once":
        D = [d for d in D if d["kind"] in ("add", "parts")]
    if a.mode == "correct" and any(a.lang not in s.get("ref", {}) for d in D for s in d["steps"][:-1]):
        raise SystemExit("no reference %s for every step" % a.lang)
    saved, cover = {}, open(os.path.join(HERE, "..", "prompts", "dialog_review.md")).read()
    if a.mode == "review":
        if a.lang != "sql" or not a.saved:
            raise SystemExit("review is for SQL and needs --saved")
        saved = {(r["id"], r["step"]): r for r in map(json.loads, open(a.saved, encoding="utf-8"))}
    env, system = {}, {}
    for d in D:
        k = d["dbname"]
        if k not in env:
            schema = os.path.join(a.schemas, d["schema"])
            env[k] = dict(base, PIPETTE_EVAL_DBNAME=k, PGDATABASE=k, PIPETTE_EVAL_SCHEMA=schema)
            system[k] = arm.system_prompt(schema) + ("" if a.mode == "once" else extra)
    if a.mode == "review" and any((d["id"], n) not in saved for d in D for n in range(1, len(d["steps"]) + 1)):
        raise SystemExit("--saved does not hold every step")
    done = {}
    if os.path.exists(a.out):
        lines = open(a.out, encoding="utf-8").read().split("\n")
        if lines.pop():                         # a last line that was not finished
            open(a.out, "w", encoding="utf-8").write("".join(x + "\n" for x in lines))
        keep = [json.loads(x) for x in lines]
        done = {(r["id"], r["step"]): r for r in keep}
    backend = R.OpenAiCompatBackend(a.model, a.openai_base_url, a.max_tokens, 0.0, json.loads(a.extra_body), timeout=1800)
    lock, faults = threading.Lock(), []

    def one(d, n, msgs):
        if (d["id"], n) in done:
            return done[d["id"], n]
        old, meta = saved.get((d["id"], n)), dict(id="%s/%d" % (d["id"], n), arm=a.mode)
        same = bool(old) and old["messages"] == msgs
        r = {k: old[k] for k in ("outcome", "query", "columns", "rows", "turns")} if same else ask(system[d["dbname"]], msgs, backend, env[d["dbname"]], meta, a.repairs)
        if a.mode == "review":
            r = dict(look(system[d["dbname"]], msgs, r, cover, backend, env[d["dbname"]], meta), reused=same)
        r = dict(id=d["id"], step=n, mode=a.mode, lang=a.lang, **r, messages=msgs)
        with lock, open(a.out, "a", encoding="utf-8") as f:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
        return r

    def dialog(d):
        steps = d["steps"]
        try:
            if a.mode == "once":
                one(d, len(steps), [{"role": "user", "content": "Question: " + steps[-1]["meaning"]}])
            answers = []
            for n in range(1, len(steps) + 1) if a.mode != "once" else ():
                r = one(d, n, history(steps[:n], answers, a.lang))
                ref = steps[n - 1].get("ref") or {}
                answers.append((r["query"], r["columns"], r["rows"]) if a.mode in ("own", "review") else (ref[a.lang], ref["columns"], ref["rows"]))
        except Exception as e:  # noqa: BLE001  the rest goes on; the missing lines are run again on resume
            with lock:
                faults.append("%s: %s" % (d["id"], str(e)[:200]))

    with cf.ThreadPoolExecutor(a.concurrency) as ex:
        list(ex.map(dialog, D))
    print("dialogs", len(D), "faults", len(faults), *faults[:3], sep=" | ")
    sys.exit(bool(faults))


if __name__ == "__main__":
    main()
