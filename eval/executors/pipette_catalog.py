#!/usr/bin/env python3
"""Turn a schema file (fixture/schema.json, or a question's own) into the catalog file the
`pipette` binary reads.

    python3 executors/pipette_catalog.py            # prints the catalog JSON
    python3 executors/pipette_catalog.py --describe # prints the schema text for a prompt

The schema file is $PIPETTE_EVAL_SCHEMA (the harness sets it to the schema of the
question being run), else fixture/schema.json. A column's `json` (the key paths that
`pipette catalog --conn ... --merge <schema file>` adds to json columns) is passed on, and so is the schema's `defaults`. `--describe` reads the schema on
stdin instead when stdin is not a terminal and not empty (the harness's
schema_render_command contract). The text is
`pipette describe` plus the column descriptions and the schema notes that every
arm is shown.
"""
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get("PIPETTE_BIN", "pipette")


def relationship_names(t):
    """Names for the foreign keys of one table whose default names would collide.

    The tool names a to-one relationship after its column without `_id`, else after the referenced
    table, and rejects a catalog in which two relationships of a table share a name (two foreign
    keys to one table whose columns do not end in `_id`, e.g. `owneruserid` and `lasteditoruserid`).
    Those are named after their columns instead: the column without a trailing `_id` or `id`,
    with `_ref` appended if that is itself a column or already taken. A foreign key that carries
    its own `name` keeps it."""
    def default(f):
        c = f["columns"]
        return c[0][:-3] if len(c) == 1 and len(c[0]) > 3 and c[0].endswith("_id") else f["references"]["table"]
    fks = t.get("foreign_keys", [])
    names = [f.get("name") or default(f) for f in fks]
    taken = {c["name"] for c in t["columns"]} | {n for n in names if names.count(n) == 1}
    out = []
    for f, n in zip(fks, names):
        if names.count(n) > 1 and not f.get("name"):
            n = "_".join(f["columns"])
            low = n.lower()
            for suffix in ("_id", "id"):
                if low.endswith(suffix) and len(n) > len(suffix):
                    n = n[:-len(suffix)]
                    break
            while n in taken:
                n += "_ref"
            taken.add(n)
            out.append(n)
        else:
            out.append(f.get("name"))
    return out


def catalog(schema):
    tables = []
    for t in schema["tables"]:
        tables.append({
            "name": t["name"],
            "columns": [
                {k: v for k, v in (("name", c["name"]), ("type", c["type"]),
                                   ("nullable", c.get("nullable", True)),
                                   ("values", c.get("values")),
                                   ("json", c.get("json"))) if v is not None}
                for c in t["columns"]],
            "primary_key": t.get("primary_key", []),
            "unique": t.get("unique", []),
            "foreign_keys": [
                {k: v for k, v in (("columns", f["columns"]), ("references", f["references"]["table"]),
                                   ("ref_columns", f["references"]["columns"]), ("name", name),
                                   ("inverse", f.get("inverse"))) if v is not None}
                for f, name in zip(t.get("foreign_keys", []), relationship_names(t))],
        })
    out = {"tables": tables}
    if schema.get("defaults"):
        out["defaults"] = schema["defaults"]
    return out


def catalog_file(schema):
    f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False)
    json.dump(catalog(schema), f)
    f.close()
    return f.name


def describe(schema):
    path = catalog_file(schema)
    try:
        text = subprocess.run([BIN, "describe", "--catalog", path], check=True,
                              capture_output=True, text=True).stdout
    finally:
        os.unlink(path)
    notes = {}
    for t in schema["tables"]:
        notes[(t["name"], None)] = t.get("description")
        for c in t["columns"]:
            notes[(t["name"], c["name"])] = c.get("description")
    out, table = [], None
    for line in text.splitlines():
        words = line.split()
        note = None
        if line.startswith("table "):
            table = words[1]
            note = notes.get((table, None))
        elif line.startswith("  ") and words and words[0] != "relationship":
            # The column is the longest name of this table that starts the line (a name may hold spaces).
            hits = [k[1] for k in notes if k[0] == table and k[1] and line[2:].startswith(k[1] + " ")]
            note = notes.get((table, max(hits, key=len))) if hits else None
        out.append(line + ("  -- " + note if note else ""))
    if schema.get("notes"):
        out.append("Notes:")
        out += ["- " + n for n in schema["notes"]]
    return "\n".join(out) + "\n"


def schema_path():
    return os.environ.get("PIPETTE_EVAL_SCHEMA") or os.path.join(HERE, "..", "fixture", "schema.json")


def load(stdin=False):
    if stdin and not sys.stdin.isatty():
        text = sys.stdin.read()
        if text.strip():
            return json.loads(text)
    with open(schema_path()) as f:
        return json.load(f)


if __name__ == "__main__":
    if "--describe" in sys.argv:
        try:
            sys.stdout.write(describe(load(stdin=True)))
        except subprocess.CalledProcessError as e:
            sys.exit("pipette describe failed (exit %d): %s" % (e.returncode, (e.stderr or e.stdout).strip()))
    else:
        json.dump(catalog(load()), sys.stdout, indent=1)
