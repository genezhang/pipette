#!/usr/bin/env python3
"""Write traps.jsonl and ordinary.jsonl from the authoring files in src/.

The SQL is authored in Python triple-quoted strings (src/traps.py, src/ordinary.py)
because hand-escaping multi-line SQL inside JSON is error-prone. The .jsonl files
are what the harness reads; they are committed, and selftest.py checks that they
match what this script produces.

    python3 questions/build.py
"""
import importlib.util
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SQL_FIELDS = ("gold_sql", "gold_sql_alt", "wrong_sql")


def tidy(sql):
    lines = [l.rstrip() for l in sql.strip("\n").split("\n")]
    indent = min((len(l) - len(l.lstrip()) for l in lines if l.strip()), default=0)
    return "\n".join(l[indent:] for l in lines).strip()


def load(name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, "src", name + ".py"))
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    out = []
    for q in m.QUESTIONS:
        q = dict(q)
        q["question"] = re.sub(r"\s+", " ", q["question"]).strip()
        for f in SQL_FIELDS:
            if f in q:
                q[f] = tidy(q[f])
        if "trap" in q:
            q["trap"] = re.sub(r"\s+", " ", q["trap"]).strip()
        q.setdefault("ordered", False)
        keys = ["id", "category", "difficulty", "question", "ordered", "gold_sql", "gold_sql_alt",
                "trap", "wrong_sql", "expect_empty"]
        out.append({k: q[k] for k in keys if k in q})
    return out


def render(name):
    return "".join(json.dumps(q, ensure_ascii=False) + "\n" for q in load(name))


def main():
    for name in ("traps", "ordinary"):
        text = render(name)
        with open(os.path.join(HERE, name + ".jsonl"), "w") as f:
            f.write(text)
        print("%s.jsonl: %d questions" % (name, text.count("\n")))


if __name__ == "__main__":
    sys.exit(main())
