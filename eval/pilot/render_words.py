#!/usr/bin/env python3
"""Schema text for the test of WORDS.md: arm S1's text (render_told.py), then the page of words and names if the database has one."""
import os
import runpy

HERE = os.path.dirname(os.path.abspath(__file__))
runpy.run_path(os.path.join(HERE, "render_told.py"), run_name="__main__")
name = os.path.basename(os.environ["PIPETTE_EVAL_SCHEMA"]).replace("schema_", "").replace(".json", "_words.md")
path = os.path.join(HERE, "definitions", name)
if os.path.exists(path):
    with open(path, encoding="utf-8") as f:
        print("\n" + f.read().strip())
