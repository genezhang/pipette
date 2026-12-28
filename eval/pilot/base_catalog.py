#!/usr/bin/env python3
"""The pilot's two databases as catalog files without any text: what the schema files say, the business's time zone, `stored_in` on
Odoo's timestamps, and the key paths of its json columns. Both T2 arms start from these; `join_text.py` adds the text.

  python3 pilot/base_catalog.py QUESTIONS_DIR OUT_DIR      (PG* set to the pilot's cluster, PIPETTE_BIN to the binary)
"""
import json, os, subprocess, sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "executors"))
import pipette_catalog  # noqa: E402

src, out = sys.argv[1:3]
for db, name, zone, stored_in in (("odoo", "pilot_odoo", "America/Los_Angeles", "UTC"), ("subscriptions", "pilot_subs", "America/New_York", None)):
    cat = pipette_catalog.catalog(json.load(open(os.path.join(src, "schema_%s.json" % db), encoding="utf-8")))
    cat = {"time_zone": zone, **cat}
    n = 0
    for t in cat["tables"]:
        for c in t["columns"]:
            if stored_in and c["type"] == "timestamp without time zone":
                c["stored_in"] = stored_in
                n += 1
    path = os.path.join(out, db + ".base.json")
    def write():
        with open(path, "w", encoding="utf-8") as f:
            json.dump(cat, f, indent=1, ensure_ascii=False)
    write()
    # Only the key paths are taken from the server: the rest stays as every arm has seen it.
    conn = "host=%s port=%s dbname=%s user=%s" % (os.environ["PGHOST"], os.environ["PGPORT"], name, os.environ["PGUSER"])
    merged = json.loads(subprocess.run([pipette_catalog.BIN, "catalog", "--conn", conn, "--merge", path],
                                       check=True, capture_output=True, text=True).stdout)
    keys = {(t["name"], c["name"]): c["json"] for t in merged["tables"] for c in t["columns"] if c.get("json")}
    for t in cat["tables"]:
        for c in t["columns"]:
            if (t["name"], c["name"]) in keys:
                c["json"] = keys[t["name"], c["name"]]
    write()
    print(db, len(cat["tables"]), "tables,", n, "columns stored in", stored_in, "and", len(keys), "with json keys")
