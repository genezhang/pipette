#!/usr/bin/env bash
# Build the Odoo database from nothing. PILOT_DIR=/path/outside/the/repo ./run_odoo.sh
# About an hour. Safe to start again after an interruption: finished steps and finished days are kept.
set -euo pipefail
cd "$(dirname "$0")"
E=./odoo_env.sh
$E up
have() { $E psql -d postgres -Atc "select 1 from pg_database where datname = '$1'" | grep -q 1; }
if ! have pilot_base; then
    $E psql -d postgres -q -c 'drop database if exists pilot_install with (force)'
    $E clock '2025-03-31 15:00:00'
    PILOT_DB=pilot_install $E odoo -i base --without-demo=True --stop-after-init
    PILOT_DB=pilot_install $E shell odoo_company.py
    PILOT_DB=pilot_install $E odoo -i account,sale_management,sale_stock,stock,purchase,crm,point_of_sale --without-demo=True --stop-after-init
    $E psql -d postgres -q -c 'alter database pilot_install rename to pilot_base'
fi
have pilot_odoo || { rm -f "$PILOT_DIR"/run/work/*; $E psql -d postgres -q -c 'create database pilot_odoo template pilot_base'; }
for try in 1 2 3 4 5; do
    grep -q '"ev": "end"' "$PILOT_DIR/run/work/ledger.jsonl" 2>/dev/null && break
    $E shell run_shell.py
done
