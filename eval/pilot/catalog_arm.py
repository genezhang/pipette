#!/usr/bin/env python3
"""The pilot's catalog files in the harness, for tests T1 and T2 of docs/design/catalog_definitions.md.

  catalog_arm.py describe pipette|sql base|text     the schema text of an arm (schema_render_command)
  catalog_arm.py run base|text                      executor: one Pipette program, on stdin, with that catalog

`base` is the catalog without text, `text` the same with it (base_catalog.py, join_text.py). They are in $PILOT_CATALOGS.
"""
import os, shutil, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "executors"))
import pipette_catalog, pipette_run  # noqa: E402


def path(which):
    db = os.path.basename(os.environ["PIPETTE_EVAL_SCHEMA"]).replace("schema_", "").replace(".json", "")
    return os.path.join(os.environ["PILOT_CATALOGS"], "%s.%s.json" % (db, which))


if sys.argv[1] == "describe":
    lang, which = sys.argv[2:4]
    sys.exit(subprocess.run([pipette_catalog.BIN, "describe", "--catalog", path(which), "--lang", lang]).returncode)


def copy(_schema):
    """The runner deletes the file it is given."""
    fd, name = tempfile.mkstemp(suffix=".json")
    os.close(fd)
    shutil.copyfile(path(sys.argv[2]), name)
    return name


pipette_catalog.catalog_file = copy
pipette_run.main()
