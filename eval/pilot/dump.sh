#!/usr/bin/env bash
# Write the two databases as plain SQL that PostgreSQL 17 loads without Odoo, plus ledgers and a manifest.
# Needs the containers up (odoo_env.sh) and the subscriptions file (subs_generate.py --out $PILOT_DIR/data).
set -euo pipefail
PILOT_DIR="${PILOT_DIR:?set PILOT_DIR to a directory outside the repository}"
cd "$(dirname "$0")"
OUT="$PILOT_DIR/dumps"; mkdir -p "$OUT"
docker exec pipette-pilot-pg pg_dump -U odoo -h 127.0.0.1 -d pilot_odoo --no-owner --no-privileges \
    | gzip -n -6 > "$OUT/pilot_odoo.sql.gz.part"
mv "$OUT/pilot_odoo.sql.gz.part" "$OUT/pilot_odoo.sql.gz"
gzip -n -6 -c "$PILOT_DIR/data/subs.sql" > "$OUT/pilot_subs.sql.gz"
gzip -n -6 -c "$PILOT_DIR/run/work/ledger.jsonl" > "$OUT/pilot_odoo_ledger.jsonl.gz"
gzip -n -6 -c "$PILOT_DIR/data/subs_ledger.jsonl" > "$OUT/pilot_subs_ledger.jsonl.gz"
(cd "$OUT" && sha256sum ./*.gz > SHA256SUMS)
ls -l "$OUT"
