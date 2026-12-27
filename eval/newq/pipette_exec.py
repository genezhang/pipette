#!/usr/bin/env python3
"""Executor for review_run.py: executors/pipette_run.py with the catalog file $PIPETTE_CATALOG_FILE, and the tool's `review` text passed on."""
import json, os, shutil, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "executors"))
import pipette_catalog, pipette_run  # noqa: E402

seen = {}


def copy(_schema):
    """The runner deletes the file it is given."""
    fd, name = tempfile.mkstemp(suffix=".json")
    os.close(fd)
    shutil.copyfile(os.environ["PIPETTE_CATALOG_FILE"], name)
    return name


class Json:
    """json, keeping the tool's output and adding its review text to what is printed."""
    @staticmethod
    def loads(s):
        seen.update(json.loads(s))
        return seen

    @staticmethod
    def dumps(o):
        if o.get("status") == "ok" and seen.get("review"):
            o = dict(o, review=seen["review"]["text"])
        return json.dumps(o)


pipette_catalog.load = lambda: None
pipette_catalog.catalog_file = copy
pipette_run.json = Json
pipette_run.main()
