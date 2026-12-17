#!/usr/bin/env python3
"""Re-check a teacher's captured conversations with the current executor, without calling the model.

    PIPETTE_BIN=/path/to/pipette python3 -I train/recheck.py --questions Q.jsonl [Q2.jsonl ...] \\
        --records RUN/records.jsonl [...] --arm pipette_conv --out OUT/records.jsonl

Each captured conversation is replayed through run_eval.run_question: turn N's reply is the teacher's
recorded turn-N reply, and the executor (whatever PIPETTE_BIN now is) decides what happens to it. So a
program the old compiler refused but the new one answers correctly ends the conversation there; a
repair turn carries the new diagnostic; a conversation that now needs a reply the teacher never wrote
ends as harness_error, which train/export_sft.py skips. The output has run_eval's record format, so
export_sft.py reads it as it reads a live run. The replies are the teacher's; nothing new is generated.

Derived from BIRD (CC BY-SA 4.0) records: write the output outside the repository.
"""
import argparse
import json
import os
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
HARNESS = os.path.dirname(HERE)
sys.path.insert(0, HARNESS)
import run_eval      # noqa: E402


class CapturedBackend:
    """Returns the teacher's recorded reply for the turn asked; past the last one, a BackendError."""
    name = "recheck"

    def __init__(self, recs):
        self.recs = recs

    def complete(self, system, messages, meta):
        turns = [t for t in self.recs[meta["id"]]["turns"] if "backend_error" not in t]
        if meta["turn"] > len(turns) or "reply" not in turns[meta["turn"] - 1]:
            raise run_eval.BackendError("recheck: the teacher wrote no reply for turn %d" % meta["turn"])
        t = turns[meta["turn"] - 1]
        return {"text": t["reply"], "prompt_tokens": t.get("prompt_tokens"),
                "completion_tokens": t.get("completion_tokens")}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--questions", required=True, nargs="+")
    ap.add_argument("--records", required=True, nargs="+")
    ap.add_argument("--arm", default="pipette_conv")
    ap.add_argument("--out", required=True)
    ap.add_argument("--concurrency", type=int, default=8)
    ap.add_argument("--limit", type=int)
    ap.add_argument("--statement-timeout-ms", type=int, default=15000)
    a = ap.parse_args()
    qs = {}
    for path in a.questions:
        for line in open(path):
            if line.strip():
                q = json.loads(line)
                qs[q["id"]] = q
    recs = {}
    for path in a.records:
        for line in open(path):
            r = json.loads(line)
            if r.get("arm") == a.arm and r.get("outcome") != "harness_error":
                recs[r["id"]] = r
    ids = [i for i in recs if i in qs]
    if a.limit:
        ids = ids[:a.limit]
    done = set()
    if os.path.exists(a.out):                     # resume
        for line in open(a.out):
            done.add(json.loads(line)["id"])
    todo = [i for i in ids if i not in done]
    arm = run_eval.load_arm(a.arm)
    env = dict(os.environ)
    env.update(arm.env)
    env["PIPETTE_EVAL_STATEMENT_TIMEOUT_MS"] = str(a.statement_timeout_ms)
    backend = CapturedBackend(recs)
    print("%d captured conversations, %d already rechecked, %d to go" % (len(ids), len(done), len(todo)),
          file=sys.stderr)

    def work(qid):
        q = qs[qid]
        n = len([t for t in recs[qid]["turns"] if "backend_error" not in t])
        rec = run_eval.run_question(q, q.get("set", "train"), arm, "", backend, q["gold_rows"],
                                    run_eval.question_env(env, q), max(n, 1))
        rec["old_outcome"] = recs[qid]["outcome"]
        return rec

    moved = Counter()
    with open(a.out, "a") as f, ThreadPoolExecutor(a.concurrency) as pool:
        for i, rec in enumerate(pool.map(work, todo), 1):
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
            f.flush()
            moved[(rec["old_outcome"], rec["outcome"])] += 1
            if i % 500 == 0:
                print("%d/%d" % (i, len(todo)), file=sys.stderr)
    for (o, n), c in sorted(moved.items(), key=lambda x: -x[1]):
        print("%-22s -> %-22s %6d" % (o, n, c))


if __name__ == "__main__":
    main()
