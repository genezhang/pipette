#!/usr/bin/env python3
"""pipette-eval harness: ask a model for a query, execute it, let it repair errors, score the result.

    python3 run_eval.py --scratch DIR --dry-run gold            # offline self-check, no model
    python3 run_eval.py --scratch DIR --backend claude-cli --limit 3
    python3 run_eval.py --host H --port P --dbname D --backend anthropic-api --arms sql_raw
    python3 run_eval.py --sets bird --categories financial --sample 20 --seed 1   # see README, BIRD Mini-Dev

Standard library only, plus `psql` on PATH for the shipped SQL executor.
See README.md for arms, executors, scoring rules and what each metric means.
"""
import argparse
import concurrent.futures
import datetime as dt
import json
import os
import random
import re
import shlex
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from collections import Counter, OrderedDict

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import pg_scratch            # noqa: E402
import scoring               # noqa: E402

DEFAULT_MODEL = "claude-sonnet-5-5"
OUTCOMES = ("correct_first_try", "correct_after_repair", "wrong_silent", "failed")
HARNESS_ERROR = "harness_error"       # the model backend failed; not a model outcome, retried by --resume
DEFAULT_REPAIR = ("Your query could not be executed. The error was:\n\n{{DIAGNOSTIC}}\n\n"
                  "Reply with a corrected query, in the same format as before.")
EMPTY_FEEDBACK = ("Your query ran and returned {{WHAT}}. If a value in a filter may be spelled differently "
                  "in the data, or a condition or join may match nothing, reply with a corrected query. "
                  "If that result is the correct answer, reply with the same query again.")
FEEDBACK_WHAT = {"zero_answer": "only 0 or NULL", "null_column": "a column that is NULL in every row",
                 "zero_column": "a column that is 0 or NULL in every row",
                 "value_elsewhere": "rows, but a value in a filter is not in the column it is compared with"}
MAX_STORED_ROWS = 50
FIXTURE_SCHEMA = os.path.join(HERE, "fixture", "schema.json")
DB_USER = None                        # set from --db-user in main()
SCHEMA_ENV = "PIPETTE_EVAL_SCHEMA"    # tells an executor which schema file the question is about


# --------------------------------------------------------------------------- schema rendering

def sql_name(obj):
    """An identifier as SQL text. A schema file gives `sql_name` (already quoted) when the name needs quotes."""
    return obj.get("sql_name") or obj["name"]


def values_text(values):
    """A column's legal values: bare when every one is a plain word, otherwise as SQL string literals
    (a value may be empty, or hold a comma or a space)."""
    if all(re.match(r"^[A-Za-z0-9_]+$", v) for v in values):
        return ", ".join(values)
    return ", ".join("'" + v.replace("'", "''") + "'" for v in values)


def render_schema(schema, style):
    """Render a schema file (fixture/schema.json or a per-question one) for a prompt.
    An arm picks the style, or supplies its own command."""
    if style == "json":
        return json.dumps(schema, indent=1)
    tables = {t["name"]: t for t in schema["tables"]}

    def ref(r):
        t = tables.get(r["table"])
        cols = {c["name"]: c for c in t["columns"]} if t else {}
        return (sql_name(t) if t else r["table"],
                [sql_name(cols[c]) if c in cols else c for c in r["columns"]])
    out = []
    for t in schema["tables"]:
        names = {c["name"]: sql_name(c) for c in t["columns"]}
        fks = {f["columns"][0]: ref(f["references"]) for f in t["foreign_keys"] if len(f["columns"]) == 1}
        uniq = {u[0] for u in t["unique"] if len(u) == 1}
        pk = t["primary_key"]
        # Constraints over several columns cannot be written on one column: they get their own lines.
        wide = []
        if len(pk) > 1:
            wide.append(("PRIMARY KEY (%s)", "primary key (%s)", pk, None))
        wide += [("UNIQUE (%s)", "unique (%s)", u, None) for u in t["unique"] if len(u) > 1]
        wide += [("FOREIGN KEY (%s) REFERENCES %s (%s)", "(%s) references %s (%s)", f["columns"],
                  ref(f["references"])) for f in t["foreign_keys"] if len(f["columns"]) > 1]

        def wide_text(i, w):
            cols = ", ".join(names[c] for c in w[2])
            return w[i] % ((cols,) if w[3] is None else (cols, w[3][0], ", ".join(w[3][1])))
        if style == "sql_ddl":
            if t.get("description"):
                out.append("-- " + t["description"])
            out.append("CREATE TABLE %s (" % sql_name(t))
            lines = []
            for c in t["columns"]:
                s = "  %s %s" % (sql_name(c), c["type"])
                if pk == [c["name"]]:
                    s += " PRIMARY KEY"
                elif not c["nullable"]:
                    s += " NOT NULL"
                if c["name"] in uniq:
                    s += " UNIQUE"
                if c["name"] in fks:
                    s += " REFERENCES %s (%s)" % (fks[c["name"]][0], fks[c["name"]][1][0])
                note = []
                if c.get("values"):
                    note.append("one of: " + values_text(c["values"]))
                if c.get("description"):
                    note.append(c["description"])
                lines.append((s, "; ".join(note)))
            lines += [("  " + wide_text(0, w), "") for w in wide]
            for i, (s, note) in enumerate(lines):
                out.append(s + ("," if i < len(lines) - 1 else "") + ("  -- " + note if note else ""))
            out.append(");")
            out.append("")
        elif style == "outline":
            out.append("table %s%s" % (sql_name(t), ": " + t["description"] if t.get("description") else ""))
            for c in t["columns"]:
                bits = [c["type"], "nullable" if c["nullable"] else "not null"]
                if pk == [c["name"]]:
                    bits.append("primary key")
                if c["name"] in uniq:
                    bits.append("unique")
                if c["name"] in fks:
                    bits.append("references %s.%s" % (fks[c["name"]][0], fks[c["name"]][1][0]))
                if c.get("values"):
                    bits.append("one of: " + values_text(c["values"]))
                s = "  - %s (%s)" % (sql_name(c), "; ".join(bits))
                if c.get("description"):
                    s += ": " + c["description"]
                out.append(s)
            out += ["  - " + wide_text(1, w) for w in wide]
            out.append("")
        else:
            raise SystemExit("unknown schema_render style %r" % style)
    prefix = "-- " if style == "sql_ddl" else ""
    out += [prefix + n for n in schema.get("notes", [])]
    return "\n".join(out).strip()


# --------------------------------------------------------------------------- arms

class Arm:
    def __init__(self, path):
        with open(path) as f:
            d = json.load(f)
        self.name = d["name"]
        self.description = d.get("description", "")
        with open(os.path.join(HERE, d["system_prompt"])) as f:
            self.template = f.read()
        if "{{SCHEMA}}" not in self.template:
            raise SystemExit("%s: the system prompt has no {{SCHEMA}} placeholder" % path)
        ex = d["executor"]
        self.executor = shlex.split(ex) if isinstance(ex, str) else list(ex)
        self.schema_render = d.get("schema_render", "sql_ddl")
        self.schema_render_command = d.get("schema_render_command")
        self.repair = d.get("repair_template", DEFAULT_REPAIR)
        # One extra turn when a query runs but returns nothing: the model is told so.
        self.empty_feedback = d.get("empty_feedback", False)
        self.env = d.get("env", {})
        self._prompts, self._lock = {}, threading.Lock()

    def system_prompt(self, schema_path=None):
        """The system prompt for one schema file (default: the fixture's). Rendered once per schema."""
        path = schema_path or FIXTURE_SCHEMA
        with self._lock:
            if path not in self._prompts:
                if self.schema_render_command:
                    cmd = self.schema_render_command
                    cmd = shlex.split(cmd) if isinstance(cmd, str) else cmd
                    with open(path) as f:
                        p = subprocess.run(cmd, stdin=f, capture_output=True, text=True, cwd=HERE,
                                           env=dict(os.environ, PIPETTE_EVAL_SCHEMA=path))
                    if p.returncode != 0:
                        raise SystemExit("arm %s: schema_render_command failed on %s:\n%s"
                                         % (self.name, path, (p.stderr or p.stdout).strip()[-2000:]))
                    text = p.stdout.strip()
                else:
                    with open(path) as f:
                        text = render_schema(json.load(f), self.schema_render)
                self._prompts[path] = self.template.replace("{{SCHEMA}}", text)
            return self._prompts[path]


def load_arm(name):
    path = name if os.path.exists(name) else os.path.join(HERE, "arms", name + ".json")
    if not os.path.exists(path):
        raise SystemExit("no such arm: %s (looked for %s)" % (name, path))
    return Arm(path)


def run_executor(cmd, query, env, timeout=180):
    """Run an executor command; always returns a dict with 'status'."""
    try:
        p = subprocess.run(cmd, input=query, env=env, cwd=HERE, capture_output=True, text=True,
                           timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"status": "error", "diagnostic": "executor timed out", "executor_fault": True}
    except OSError as e:
        return {"status": "error", "diagnostic": "cannot start executor: %s" % e, "executor_fault": True}
    try:
        r = json.loads(p.stdout)
        if r.get("status") == "ok" and isinstance(r.get("rows"), list):
            r.setdefault("columns", [])
            r.setdefault("notes", [])
            return r
        if r.get("status") == "error":
            r["diagnostic"] = str(r.get("diagnostic", ""))
            return r
    except (ValueError, AttributeError):
        pass
    return {"status": "error", "executor_fault": True,
            "diagnostic": "executor did not print a valid result object (exit %d): %s"
                          % (p.returncode, (p.stderr or p.stdout).strip()[:500])}


# --------------------------------------------------------------------------- model backends

class BackendError(Exception):
    pass


class ReplayBackend:
    """Reads canned replies: DIR/<arm>/<id>.turn<N>.txt, then DIR/<id>.turn<N>.txt, then (turn 1) DIR/<id>.txt."""
    name = "replay"

    def __init__(self, directory):
        self.dir = directory

    def complete(self, system, messages, meta):
        turn, qid, arm = meta["turn"], meta["id"], meta["arm"]
        cands = [os.path.join(self.dir, arm, "%s.turn%d.txt" % (qid, turn)),
                 os.path.join(self.dir, "%s.turn%d.txt" % (qid, turn))]
        if turn == 1:
            cands += [os.path.join(self.dir, arm, qid + ".txt"), os.path.join(self.dir, qid + ".txt")]
        for c in cands:
            if os.path.exists(c):
                with open(c) as f:
                    return {"text": f.read()}
        raise BackendError("replay: no file for %s turn %d (tried %s)" % (qid, turn, cands[0]))


def flatten(messages):
    """One prompt text for a backend that takes a single user message."""
    if len(messages) == 1:
        return messages[0]["content"]
    parts = []
    for m in messages:
        tag = "user" if m["role"] == "user" else "assistant"
        parts.append("<%s_turn>\n%s\n</%s_turn>" % (tag, m["content"], tag))
    return ("This is the conversation so far. Reply as the assistant to the last user turn.\n\n"
            + "\n\n".join(parts))


class ClaudeCliBackend:
    """`claude -p`: a single-turn completion with no tools. Repair turns resend the transcript as one prompt."""
    name = "claude-cli"

    def __init__(self, model, binary="claude", bare=False, extra=None, timeout=600):
        self.model, self.binary, self.bare, self.extra, self.timeout = model, binary, bare, extra or [], timeout
        self.cwd = tempfile.mkdtemp(prefix="pipette-eval-claude-")   # no project files, no CLAUDE.md

    def complete(self, system, messages, meta):
        cmd = [self.binary, "-p", "--model", self.model, "--system-prompt", system, "--tools", "",
               "--output-format", "json", "--no-session-persistence", "--strict-mcp-config",
               "--disable-slash-commands"]
        if self.bare:
            cmd.append("--bare")
        cmd += self.extra
        try:
            p = subprocess.run(cmd, input=flatten(messages), capture_output=True, text=True,
                               timeout=self.timeout, cwd=self.cwd)
        except (OSError, subprocess.TimeoutExpired) as e:
            raise BackendError("claude-cli: %s" % e)
        if p.returncode != 0:
            raise BackendError("claude-cli exit %d: %s" % (p.returncode, (p.stderr or p.stdout).strip()[:500]))
        try:
            d = json.loads(p.stdout)
        except ValueError:
            return {"text": p.stdout}
        if isinstance(d, list):               # some versions print the event list; the last is the result
            d = next((e for e in reversed(d) if isinstance(e, dict) and e.get("type") == "result"), {})
        if d.get("is_error"):
            raise BackendError("claude-cli reported an error: %s" % str(d.get("result"))[:500])
        if not isinstance(d.get("result"), str):
            raise BackendError("claude-cli: no 'result' text in the JSON output")
        u = d.get("usage") or {}
        out = {"text": d["result"]}
        if "output_tokens" in u:
            out["prompt_tokens"] = sum(u.get(k) or 0 for k in (
                "input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"))
            out["completion_tokens"] = u["output_tokens"]
        return out


class AnthropicApiBackend:
    """Messages API over urllib. Needs ANTHROPIC_API_KEY. No sampling parameters are sent."""
    name = "anthropic-api"

    def __init__(self, model, max_tokens=16000, effort=None, timeout=600):
        self.key = os.environ.get("ANTHROPIC_API_KEY")
        if not self.key:
            raise SystemExit("--backend anthropic-api needs ANTHROPIC_API_KEY in the environment")
        self.url = os.environ.get("ANTHROPIC_BASE_URL", "https://api.anthropic.com").rstrip("/") + "/v1/messages"
        self.version = os.environ.get("ANTHROPIC_VERSION", "2026-10-21")
        self.model, self.max_tokens, self.effort, self.timeout = model, max_tokens, effort, timeout

    def complete(self, system, messages, meta):
        body = {"model": self.model, "max_tokens": self.max_tokens, "system": system, "messages": messages}
        if self.effort:
            body["output_config"] = {"effort": self.effort}
        data = json.dumps(body).encode()
        last = None
        for attempt in range(5):
            req = urllib.request.Request(self.url, data=data, method="POST", headers={
                "content-type": "application/json", "x-api-key": self.key,
                "anthropic-version": self.version})
            try:
                with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                    d = json.loads(resp.read().decode())
                break
            except urllib.error.HTTPError as e:
                last = "HTTP %d: %s" % (e.code, e.read().decode(errors="replace")[:500])
                if e.code not in (408, 409, 429, 500, 502, 503, 504, 529):
                    raise BackendError("anthropic-api " + last)
                wait = float(e.headers.get("retry-after") or 2 ** attempt)
            except (urllib.error.URLError, OSError) as e:
                last, wait = str(e), 2 ** attempt
            time.sleep(min(wait, 60))
        else:
            raise BackendError("anthropic-api, after retries: %s" % last)
        if d.get("stop_reason") == "refusal":
            raise BackendError("anthropic-api: the model declined the request (stop_reason refusal)")
        text = "".join(b.get("text", "") for b in d.get("content", []) if b.get("type") == "text")
        u = d.get("usage") or {}
        out = {"text": text, "stop_reason": d.get("stop_reason")}
        if "output_tokens" in u:
            out["prompt_tokens"] = sum(u.get(k) or 0 for k in (
                "input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"))
            out["completion_tokens"] = u["output_tokens"]
        return out


class OpenAiCompatBackend:
    """An OpenAI-compatible /v1/chat/completions endpoint, e.g. llama.cpp's `llama-server` or vLLM.
    Base URL from --openai-base-url or OPENAI_BASE_URL (default http://127.0.0.1:8080/v1); a key from
    OPENAI_API_KEY if the server wants one. Greedy decoding (temperature 0) unless --temperature is given.
    `extra_body` is merged into each request (a llama.cpp `grammar`, `chat_template_kwargs`, ...)."""
    name = "openai-compat"

    def __init__(self, model, base_url=None, max_tokens=4096, temperature=0.0, extra_body=None, timeout=900):
        self.url = (base_url or os.environ.get("OPENAI_BASE_URL") or "http://127.0.0.1:8080/v1").rstrip("/") \
            + "/chat/completions"
        self.key = os.environ.get("OPENAI_API_KEY")
        self.model, self.max_tokens, self.temperature = model, max_tokens, temperature
        self.extra_body, self.timeout = extra_body or {}, timeout

    def complete(self, system, messages, meta):
        body = {"model": self.model, "max_tokens": self.max_tokens, "temperature": self.temperature,
                "messages": [{"role": "system", "content": system}] + list(messages)}
        body.update(self.extra_body)
        data = json.dumps(body).encode()
        headers = {"content-type": "application/json"}
        if self.key:
            headers["authorization"] = "Bearer " + self.key
        last = None
        for attempt in range(5):
            req = urllib.request.Request(self.url, data=data, method="POST", headers=headers)
            t0 = time.monotonic()
            try:
                with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                    d = json.loads(resp.read().decode())
                break
            except urllib.error.HTTPError as e:
                last = "HTTP %d: %s" % (e.code, e.read().decode(errors="replace")[:500])
                if e.code not in (408, 429, 500, 502, 503, 504):
                    raise BackendError("openai-compat " + last)
            except (urllib.error.URLError, OSError) as e:
                last = str(e)
            time.sleep(min(2 ** attempt, 30))
        else:
            raise BackendError("openai-compat, after retries: %s" % last)
        try:
            choice = d["choices"][0]
            text = choice["message"].get("content") or ""
        except (KeyError, IndexError, TypeError):
            raise BackendError("openai-compat: no choices in the response: %s" % str(d)[:300])
        out = {"text": text, "stop_reason": choice.get("finish_reason"),
               "seconds": round(time.monotonic() - t0, 3)}
        u = d.get("usage") or {}
        if "completion_tokens" in u:
            out["prompt_tokens"] = u.get("prompt_tokens")
            out["completion_tokens"] = u["completion_tokens"]
        return out


# --------------------------------------------------------------------------- one question

def empty_feedback_text(rows, nothing, feedback):
    """EMPTY_FEEDBACK for an answer that looks like nothing matched, with what the data says."""
    if nothing:
        what = "no rows" if not rows else "only NULL"
    else:
        what = FEEDBACK_WHAT.get(feedback["kind"], "an answer that may mean a condition matched nothing")
    text = EMPTY_FEEDBACK.replace("{{WHAT}}", what)
    notes = (feedback or {}).get("notes") or []
    if notes:
        text += "\n\nWhat the data says:\n" + "\n".join("- " + n for n in notes)
    return text


_FENCE = re.compile(r"```[^\n`]*\n(.*?)```", re.S)


def extract_query(reply):
    """The last fenced block if there is one, otherwise the whole reply."""
    blocks = _FENCE.findall(reply)
    return (blocks[-1] if blocks else reply).strip()


def covered_readings(q, answers, as_set):
    """The names of the intended readings matched by some answer, each answer used for one reading only
    (within the float tolerance one number can match two). As many readings as possible are matched."""
    answers = list(answers)
    fits = [[i for i, rows in enumerate(answers)
             if scoring.compare(g["gold_rows"], rows, q["ordered"], as_set=as_set,
                                float_tolerance=q.get("float_tolerance"))[0]] for g in q["readings"]]
    owner = {}

    def place(k, tried):
        for i in fits[k]:
            if i not in tried:
                tried.add(i)
                if i not in owner or place(owner[i], tried):
                    owner[i] = k
                    return True
        return False
    for k in range(len(fits)):
        place(k, set())
    return [g["name"] for k, g in enumerate(q["readings"]) if k in owner.values()]


def run_question(q, set_name, arm, system, backend, gold_rows, env, max_turns):
    messages = [{"role": "user", "content": "Question: " + q["question"]}]
    rec = OrderedDict(id=q["id"], set=set_name, arm=arm.name, category=q["category"],
                      ordered=q["ordered"], backend=backend.name, turns=[])
    as_set = q.get("compare") == "set"
    if as_set:
        rec["compare"] = "set"
    outcome = None
    nudged = False
    for turn in range(1, max_turns + 1):
        prompt_chars = len(system) + sum(len(m["content"]) for m in messages)
        t0 = time.time()
        try:
            reply = backend.complete(system, messages, {"turn": turn, "id": q["id"], "arm": arm.name})
        except BackendError as e:
            rec["turns"].append({"turn": turn, "backend_error": str(e)})
            outcome = HARNESS_ERROR
            break
        text = reply["text"]
        query = extract_query(text)
        res = run_executor(arm.executor, query, env)
        t = OrderedDict(turn=turn, prompt_chars=prompt_chars, completion_chars=len(text),
                        prompt_tokens=reply.get("prompt_tokens"),
                        completion_tokens=reply.get("completion_tokens"),
                        model_seconds=round(time.time() - t0, 3), reply=text, query=query,
                        status=res["status"])
        rows = res.get("rows") or []
        nothing = res["status"] == "ok" and (not rows or (len(rows) == 1 and all(v is None for v in rows[0])))
        # The Pipette runner also flags an answer of zeros, a column null in every row, and a filter
        # value found in another place than the column it is compared with, and says what the data holds.
        flagged = res["status"] == "ok" and res.get("feedback")
        if (nothing or flagged) and arm.empty_feedback and not nudged and turn < max_turns:
            nudged = True
            t.update(row_count=len(rows), empty_feedback=True)
            if flagged:
                t["feedback"] = res["feedback"]
            rec["turns"].append(t)
            messages.append({"role": "assistant", "content": text})
            messages.append({"role": "user", "content": empty_feedback_text(rows, nothing, res.get("feedback"))})
            continue
        if res["status"] == "ok":
            same, why = scoring.compare(gold_rows, res["rows"], q["ordered"], as_set=as_set,
                                        float_tolerance=q.get("float_tolerance"))
            t.update(columns=res["columns"], row_count=len(res["rows"]),
                     rows=res["rows"][:MAX_STORED_ROWS], notes=res.get("notes", []),
                     matches_gold=same, compare=why)
            if res.get("readings"):
                t["readings"] = dict(res["readings"])
                rows_by = t["readings"].pop("rows", None) or {}
                if q.get("readings"):
                    # An ambiguity-set question: which intended readings some answer matches.
                    t["readings"]["covered"] = covered_readings(q, rows_by.values(), as_set)
            rec["turns"].append(t)
            outcome = ("correct_first_try" if turn == 1 else "correct_after_repair") if same else "wrong_silent"
            break
        t["diagnostic"] = res["diagnostic"]
        if res.get("executor_fault"):
            t["executor_fault"] = True
        rec["turns"].append(t)
        messages.append({"role": "assistant", "content": text})
        messages.append({"role": "user", "content": arm.repair.replace("{{DIAGNOSTIC}}", res["diagnostic"])})
    rec["outcome"] = outcome or "failed"
    # the conversation as last sent to the model (the last turn's own reply is in turns[-1]["reply"]):
    # train/export_sft.py rebuilds training examples from it
    rec["messages"] = messages
    done = [t for t in rec["turns"] if "backend_error" not in t]
    rec["n_turns"] = len(done)
    rec["prompt_chars"] = sum(t["prompt_chars"] for t in done)
    rec["completion_chars"] = sum(t["completion_chars"] for t in done)
    has_tok = bool(done) and all(t["prompt_tokens"] is not None for t in done)
    rec["prompt_tokens"] = sum(t["prompt_tokens"] for t in done) if has_tok else None
    rec["completion_tokens"] = sum(t["completion_tokens"] for t in done) if has_tok else None
    return rec


# --------------------------------------------------------------------------- summary

def rate(n, d):
    return round(n / d, 4) if d else None


def summarise_group(recs):
    scored = [r for r in recs if r["outcome"] in OUTCOMES]
    n = len(scored)
    c = Counter(r["outcome"] for r in scored)
    out = OrderedDict(n=n, harness_errors=len(recs) - n)
    for o in OUTCOMES:
        out[o] = c[o]
        out[o + "_rate"] = rate(c[o], n)
    out["correct_rate"] = rate(c["correct_first_try"] + c["correct_after_repair"], n)
    out["mean_turns"] = round(sum(r["n_turns"] for r in scored) / n, 3) if n else None
    tok = [r for r in scored if r.get("prompt_tokens") is not None]
    if scored and len(tok) == n:
        out["usage_unit"] = "tokens"
        out["mean_prompt"] = round(sum(r["prompt_tokens"] for r in tok) / n, 1)
        out["mean_completion"] = round(sum(r["completion_tokens"] for r in tok) / n, 1)
    else:
        out["usage_unit"] = "characters"
        out["mean_prompt"] = round(sum(r["prompt_chars"] for r in scored) / n, 1) if n else None
        out["mean_completion"] = round(sum(r["completion_chars"] for r in scored) / n, 1) if n else None
    return out


def summarise(records, meta):
    groups = OrderedDict()
    for r in records:
        groups.setdefault((r["arm"], r["set"]), []).append(r)
    res = []
    for (arm, set_name), recs in groups.items():
        g = OrderedDict(arm=arm, set=set_name)
        g.update(summarise_group(recs))
        cats = OrderedDict()
        for r in recs:
            cats.setdefault(r["category"], []).append(r)
        g["by_category"] = OrderedDict((c, summarise_group(rs)) for c, rs in sorted(cats.items()))
        res.append(g)
    return OrderedDict(meta=meta, results=res)


def pct(x):
    return "-" if x is None else "%.1f%%" % (100 * x)


def summary_md(s):
    m = s["meta"]
    out = ["# pipette-eval run %s" % m["run_id"], "",
           "- backend: `%s`, model: `%s`" % (m["backend"], m["model"]),
           "- max turns: %d, seed: %s, limit: %s" % (m["max_turns"], m["seed"], m["limit"])
           + ("".join(", %s: %s" % (k, m[k]) for k in ("sample", "categories") if m.get(k) is not None)),
           "- database: %s" % m["database"], "",
           "Rates are over the questions that were scored; `harness err` counts questions where the "
           "model backend itself failed (not a model outcome; `--resume` retries them).", "",
           "| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns "
           "| mean prompt | mean completion | unit | harness err |",
           "|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for g in s["results"]:
        out.append("| %s | %s | %d | %s | %s | %s | %s | %s | %s | %s | %s | %d |" % (
            g["arm"], g["set"], g["n"], pct(g["correct_first_try_rate"]),
            pct(g["correct_after_repair_rate"]), pct(g["wrong_silent_rate"]), pct(g["failed_rate"]),
            g["mean_turns"], g["mean_prompt"], g["mean_completion"], g["usage_unit"], g["harness_errors"]))
    for g in s["results"]:
        out += ["", "## %s / %s by category" % (g["arm"], g["set"]), "",
                "| category | n | correct 1st try | correct after repair | wrong, silent | failed |",
                "|---|---|---|---|---|---|"]
        for c, x in g["by_category"].items():
            out.append("| %s | %d | %d | %d | %d | %d |" % (
                c, x["n"], x["correct_first_try"], x["correct_after_repair"], x["wrong_silent"], x["failed"]))
    return "\n".join(out) + "\n"


# --------------------------------------------------------------------------- main

def load_set(name):
    """A set is a .jsonl path, questions/<name>.jsonl, or <name>/questions.jsonl (e.g. `bird`)."""
    cands = [name, os.path.join(HERE, "questions", name + ".jsonl"), os.path.join(HERE, name, "questions.jsonl")]
    path = next((c for c in cands if os.path.isfile(c)), None)
    if not path:
        raise SystemExit("no such question set: %s (looked for %s)" % (name, ", ".join(cands[1:])))
    with open(path) as f:
        return [json.loads(l) for l in f if l.strip()]


def schema_path(q):
    """Absolute path of the schema file a question names (relative to this directory), or None."""
    if not q.get("schema"):
        return None
    path = os.path.normpath(os.path.join(HERE, q["schema"]))
    if not os.path.isfile(path):
        raise SystemExit("%s: schema file %s does not exist" % (q["id"], path))
    return path


def question_env(env, q):
    """The environment for an executor running one question's query."""
    env = dict(env)
    if q.get("dbname"):                 # a question set spread over several databases (BIRD train, dev)
        env["PGDATABASE"] = q["dbname"]
    if DB_USER:                         # --db-user: the role model-written (and gold) queries run as
        env["PGUSER"] = DB_USER
    if q.get("branch"):                 # a question answered by one branch of a fork
        env["PIPETTE_EVAL_BRANCH"] = q["branch"]
    else:
        env.pop("PIPETTE_EVAL_BRANCH", None)
    path = schema_path(q)
    if path:
        env[SCHEMA_ENV] = path
    else:
        env.pop(SCHEMA_ENV, None)
    return env


def sample(qs, n, seed):
    """A seeded random sample of n questions, spread over the categories in proportion to their sizes
    (largest remainder). The questions keep their order in the set."""
    if n >= len(qs):
        return qs
    rng = random.Random(seed)
    cats = OrderedDict()
    for i, q in enumerate(qs):
        cats.setdefault(q["category"], []).append(i)
    share = {c: n * len(ix) / len(qs) for c, ix in cats.items()}
    take = {c: int(share[c]) for c in cats}
    rest = sorted(cats, key=lambda c: (-(share[c] - take[c]), c))
    for c in rest[:n - sum(take.values())]:
        take[c] += 1
    picked = set()
    for c in sorted(cats):
        picked.update(rng.sample(cats[c], take[c]))
    return [q for i, q in enumerate(qs) if i in picked]


def read_records(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        return [json.loads(l) for l in f if l.strip()]


def write_dry_run_replay(directory, sets, field):
    os.makedirs(directory, exist_ok=True)
    for qs in sets.values():
        for q in qs:
            sql = q.get(field) or q["gold_sql"]       # ordinary questions have no wrong_sql
            with open(os.path.join(directory, q["id"] + ".turn1.txt"), "w") as f:
                f.write("Here is the query.\n\n```sql\n%s\n```\n" % sql)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--arms", default="sql_raw,sql_checklist", help="comma-separated arm names or arm files")
    ap.add_argument("--sets", default="traps,ordinary", help="comma-separated question sets")
    ap.add_argument("--backend", choices=["claude-cli", "anthropic-api", "openai-compat", "replay"], default="claude-cli")
    ap.add_argument("--model", default=DEFAULT_MODEL)
    ap.add_argument("--max-turns", type=int, default=3,
                    help="model replies allowed per question, the same for every arm (default 3)")
    ap.add_argument("--categories", help="comma-separated: only the questions of these categories "
                                         "(for the bird set, the db_ids)")
    ap.add_argument("--sample", type=int, metavar="N",
                    help="a random sample of N questions of each set, drawn with --seed and spread over "
                         "the categories in proportion; applied after --categories, before --limit")
    ap.add_argument("--limit", type=int, help="only the first N questions of each set")
    ap.add_argument("--seed", type=int, default=0,
                    help="draws --sample and shuffles the order in which questions are run; recorded in "
                         "the summary. No sampling seed is sent to the model (the API takes none).")
    ap.add_argument("--concurrency", type=int, default=4)
    ap.add_argument("--run-id", help="results/<run-id>/ (default: a timestamp)")
    ap.add_argument("--results-dir", default=os.path.join(HERE, "results"))
    ap.add_argument("--resume", action="store_true",
                    help="with --run-id: skip questions already recorded (harness errors are retried)")
    ap.add_argument("--dry-run", choices=["gold", "wrong"],
                    help="no model: replay each question's gold_sql (or wrong_sql) as the model's reply")
    ap.add_argument("--replay-dir", help="for --backend replay")
    ap.add_argument("--openai-base-url", help="for --backend openai-compat (default $OPENAI_BASE_URL "
                    "or http://127.0.0.1:8080/v1)")
    ap.add_argument("--temperature", type=float, default=0.0, help="for --backend openai-compat")
    ap.add_argument("--db-user", default=os.environ.get("PIPETTE_EVAL_DB_USER"),
                    help="role every query (gold and model) runs as, e.g. pipette_reader from "
                         "bird/setup_bird.py reader; default: the connection's own user")
    ap.add_argument("--extra-body", default="{}", help="for --backend openai-compat: JSON merged into each request")
    ap.add_argument("--claude-bin", default="claude")
    ap.add_argument("--claude-bare", action="store_true",
                    help="pass --bare to claude (no hooks, no CLAUDE.md, no memory; needs ANTHROPIC_API_KEY)")
    ap.add_argument("--claude-extra-args", default="", help="extra arguments for claude, shell-quoted")
    ap.add_argument("--effort", help="anthropic-api: output_config.effort (low/medium/high/xhigh/max)")
    ap.add_argument("--max-tokens", type=int, default=16000)
    ap.add_argument("--statement-timeout-ms", type=int, default=15000)
    ap.add_argument("--gold-executor", default="python3 executors/sql_psql.py",
                    help="executor used to compute the expected result from gold_sql")
    ap.add_argument("--load", action="store_true", help="(re)load the fixture into the database first")
    ap.add_argument("--quiet", action="store_true")
    pg_scratch.add_conn_args(ap)
    a = ap.parse_args(argv)
    global DB_USER
    DB_USER = a.db_user

    if a.scratch:
        pg_scratch.start(a.scratch, int(a.port or pg_scratch.DEFAULT_PORT))
    env = pg_scratch.conn_env(a)
    env["PIPETTE_EVAL_STATEMENT_TIMEOUT_MS"] = str(a.statement_timeout_ms)
    if a.load:
        pg_scratch.load_fixture(env)

    run_id = a.run_id or dt.datetime.now().strftime("%Y%m%d-%H%M%S")
    out_dir = os.path.join(a.results_dir, run_id)
    os.makedirs(out_dir, exist_ok=True)
    rec_path = os.path.join(out_dir, "records.jsonl")
    if os.path.exists(rec_path) and not a.resume:
        raise SystemExit("%s already has records; pass --resume or another --run-id" % out_dir)

    arms = [load_arm(n) for n in a.arms.split(",") if n]
    sets = OrderedDict()
    cats = set(c for c in a.categories.split(",") if c) if a.categories else None
    for name in [s for s in a.sets.split(",") if s]:
        qs = load_set(name)
        if cats is not None:
            qs = [q for q in qs if q["category"] in cats]
        if a.sample is not None:
            qs = sample(qs, a.sample, a.seed)
        set_name = os.path.splitext(os.path.basename(name))[0]
        if os.path.isfile(name) and set_name == "questions":      # path/to/bird/questions.jsonl -> bird
            set_name = os.path.basename(os.path.dirname(os.path.abspath(name)))
        sets[set_name] = qs[:a.limit] if a.limit else qs

    if a.dry_run:
        a.backend, a.model = "replay", "dry-run:" + a.dry_run
        a.replay_dir = os.path.join(out_dir, "replay")
        write_dry_run_replay(a.replay_dir, sets, "gold_sql" if a.dry_run == "gold" else "wrong_sql")
    if a.backend == "replay":
        if not a.replay_dir:
            raise SystemExit("--backend replay needs --replay-dir (or use --dry-run)")
        backend = ReplayBackend(a.replay_dir)
    elif a.backend == "claude-cli":
        backend = ClaudeCliBackend(a.model, a.claude_bin, a.claude_bare, shlex.split(a.claude_extra_args))
    elif a.backend == "openai-compat":
        backend = OpenAiCompatBackend(a.model, a.openai_base_url, a.max_tokens, a.temperature,
                                      json.loads(a.extra_body))
    else:
        backend = AnthropicApiBackend(a.model, a.max_tokens, a.effort)

    # expected results, from gold_sql
    gold_cmd = shlex.split(a.gold_executor)
    gold = {}
    todo = []
    for set_name, qs in sets.items():
        for q in qs:
            if "gold_rows" in q:        # computed elsewhere (BIRD's gold, run on the original SQLite)
                gold[(set_name, q["id"])] = q["gold_rows"]
            else:
                todo.append((set_name, q))
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, a.concurrency)) as pool:
        results = pool.map(lambda sq: run_executor(gold_cmd, sq[1]["gold_sql"], question_env(env, sq[1])), todo)
        for (set_name, q), r in zip(todo, results):
            if r["status"] != "ok":
                raise SystemExit("gold_sql of %s failed on %s: %s\n(is the fixture loaded? "
                                 "python3 pg_scratch.py load ...)" % (q["id"], pg_scratch.describe(env),
                                                                    r["diagnostic"]))
            gold[(set_name, q["id"])] = r["rows"]

    previous = read_records(rec_path) if a.resume else []
    kept = [r for r in previous if r["outcome"] != HARNESS_ERROR]
    done = {(r["arm"], r["set"], r["id"]) for r in kept}
    if a.resume and len(kept) != len(previous):
        with open(rec_path, "w") as f:
            for r in kept:
                f.write(json.dumps(r) + "\n")

    tasks = []
    for arm in arms:
        arm_env = dict(env, **{k: str(v) for k, v in arm.env.items()})
        for set_name, qs in sets.items():
            for q in qs:
                if (arm.name, set_name, q["id"]) not in done:
                    tasks.append((q, set_name, arm, arm.system_prompt(schema_path(q)), question_env(arm_env, q)))
    random.Random(a.seed).shuffle(tasks)
    if not a.quiet:
        print("run %s: %d to run, %d already recorded; backend %s; %s" % (
            run_id, len(tasks), len(done), backend.name, pg_scratch.describe(env)), file=sys.stderr)

    lock = threading.Lock()
    records = list(kept)

    def work(task):
        q, set_name, arm, system, arm_env = task
        rec = run_question(q, set_name, arm, system, backend, gold[(set_name, q["id"])], arm_env, a.max_turns)
        with lock:
            with open(rec_path, "a") as f:
                f.write(json.dumps(rec) + "\n")
            records.append(rec)
            if not a.quiet:
                print("  %-14s %-9s %-28s %s" % (arm.name, set_name, q["id"], rec["outcome"]), file=sys.stderr)

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, a.concurrency)) as pool:
        for f in [pool.submit(work, t) for t in tasks]:
            f.result()

    order = {(arm.name, s, q["id"]): i for i, (arm, s, q) in enumerate(
        (arm, s, q) for arm in arms for s, qs in sets.items() for q in qs)}
    records.sort(key=lambda r: order.get((r["arm"], r["set"], r["id"]), 1 << 30))
    meta = OrderedDict(run_id=run_id, backend=backend.name, model=a.model, max_turns=a.max_turns,
                       seed=a.seed, limit=a.limit, sample=a.sample,
                       categories=sorted(cats) if cats is not None else None, arms=[x.name for x in arms], sets=list(sets),
                       database=pg_scratch.describe(env), max_tokens=a.max_tokens,
                       extra_body=json.loads(a.extra_body) if a.backend == "openai-compat" else None,
                       finished_at=dt.datetime.now().isoformat(timespec="seconds"))
    s = summarise(records, meta)
    with open(os.path.join(out_dir, "summary.json"), "w") as f:
        json.dump(s, f, indent=2)
    with open(os.path.join(out_dir, "summary.md"), "w") as f:
        f.write(summary_md(s))
    if not a.quiet:
        print(summary_md(s))
        print("results in", out_dir, file=sys.stderr)
    return s


if __name__ == "__main__":
    main()
