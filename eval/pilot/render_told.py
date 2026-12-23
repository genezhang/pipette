#!/usr/bin/env python3
"""Schema text for arm S1: the tables as S0 sees them, then the database's description and the page of definitions."""
import json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(1, os.path.join(HERE, ".."))
from run_eval import render_schema  # noqa: E402

name = os.path.basename(os.environ["PIPETTE_EVAL_SCHEMA"]).replace("schema_", "").replace(".json", ".md")
print(render_schema(json.load(sys.stdin), "sql_ddl"))
for title, d in (("About the company and its tables", "descriptions"), ("Definitions and defaults", "definitions")):
    with open(os.path.join(HERE, d, name), encoding="utf-8") as f:
        print("\n# %s\n\n%s" % (title, f.read().strip()))
