#!/usr/bin/env python3
"""CONCEPTS.md: the catalog's text, with the ready-made views in a section of their own before the definitions, as on SQL's page."""
import os, subprocess, sys

views = open(os.path.join(os.environ["PILOT_CATALOGS"], "views_section.txt"), encoding="utf-8").read()
text = subprocess.run([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), "catalog_arm.py"), "describe", "pipette", "text"], check=True, capture_output=True, text=True).stdout
mark = "\nDefinitions (write"
assert text.count(mark) == 1
print(text.replace(mark, "\n" + views.strip() + "\n" + mark), end="")
