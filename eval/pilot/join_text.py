#!/usr/bin/env python3
"""Put the moved text (catalog_text/*.json) into the catalogs without text, and check that nothing of the two pages was lost.

  python3 pilot/join_text.py CATALOG_DIR

It prints every word group of the pages that the catalog does not have, for a person to read: the rule was to move the text and not to reword it.
"""
import json, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))


def words(s):
    return re.findall(r"[a-z0-9_]+(?:[.'][a-z0-9_]+)*|<>|<=|>=|[<>=*/]", s.lower().replace("|", " ").replace("`", " ").replace("**", " "))


def main(out):
    for db in ("odoo", "subscriptions"):
        cat = json.load(open(os.path.join(out, db + ".base.json"), encoding="utf-8"))
        text = json.load(open(os.path.join(HERE, "catalog_text", db + ".json"), encoding="utf-8"))
        tables = dict(text["tables"])
        for t in cat["tables"]:
            told = tables.pop(t["name"], {})
            if told.get("description"):
                t["description"] = told["description"]
            columns = dict(told.get("columns", {}))
            for c in t["columns"]:
                if c["name"] in columns:
                    c["description"] = columns.pop(c["name"])
            if columns:
                sys.exit("%s.%s: no such columns: %s" % (db, t["name"], sorted(columns)))
        if tables:
            sys.exit("%s: no such tables: %s" % (db, sorted(tables)))
        cat = {"about": text["about"], **cat, "definitions": text["definitions"]}
        with open(os.path.join(out, db + ".text.json"), "w", encoding="utf-8") as f:
            json.dump(cat, f, indent=1, ensure_ascii=False)

        moved = [*text["about"]]
        for n, t in text["tables"].items():
            moved.append(n + " " + t.get("description", ""))
            moved += [n + " " + c + " " + d for c, d in t.get("columns", {}).items()]
        for d in text["definitions"]:
            moved += [" ".join([d["name"], d["says"], *d.get("also_called", [])]), d.get("sql", "")]
        N = 3
        have = set()
        for m in moved:
            w = words(m)
            have |= {tuple(w[i:i + N]) for i in range(len(w))} | {tuple(w[i:i + 2]) for i in range(len(w))}
        print("== %s: %d paragraphs, %d tables, %d columns described, %d definitions" % (
            db, len(text["about"]), sum(1 for t in cat["tables"] if t.get("description")),
            sum(1 for t in cat["tables"] for c in t["columns"] if c.get("description")), len(text["definitions"])))
        for page in ("descriptions", "definitions"):
            for n, line in enumerate(open(os.path.join(HERE, page, db + ".md"), encoding="utf-8"), 1):
                w = words(line)
                lost = [i for i in range(len(w) - 1) if tuple(w[i:i + N]) not in have and tuple(w[i:i + 2]) not in have]
                if lost and not line.startswith("#"):
                    print("  %s:%d  %s\n      not found: %s" % (page, n, line.strip()[:200], "; ".join(" ".join(w[i:i + 2]) for i in lost)[:200]))


main(sys.argv[1])
