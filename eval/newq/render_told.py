#!/usr/bin/env python3
"""Schema text for the arm with definitions: the tables, then the description and the definitions page that lie beside the schema file."""
import json, os, sys

sys.path.insert(1, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
from run_eval import render_schema  # noqa: E402

print(render_schema(json.load(sys.stdin), "sql_ddl"))
for title, name in (("About the company and its tables", "description.md"), ("Definitions and defaults", "definitions.md")):
    with open(os.path.join(os.path.dirname(os.environ["PIPETTE_EVAL_SCHEMA"]), name), encoding="utf-8") as f:
        print("\n# %s\n\n%s" % (title, f.read().strip()))
