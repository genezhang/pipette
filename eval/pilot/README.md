# Pilot databases

Two PostgreSQL databases for the pilot in `docs/design/column_facts.md` §4: an Odoo 19 Community company, and a small
subscriptions schema. This directory holds the scripts that make them, a description of each, and an answer oracle.
**No data and none of Odoo's code is here** (Odoo is LGPL-3): dumps and ledgers live outside the repository, in
`$PILOT_DIR`.

| File | What |
|---|---|
| `descriptions/odoo.md`, `descriptions/subscriptions.md` | What a question writer gets. They describe and do not warn: whoever writes questions stays blind to our rules, so do not add pitfalls here, and do not hand over this README or the scripts |
| `odoo_env.sh` | The two containers, their private network and their clock |
| `run_odoo.sh`, `odoo_company.py`, `run_shell.py`, `odoo_setup.py`, `odoo_catalog.py`, `odoo_generate.py` | Install Odoo, enter master data, enter 14 months of business |
| `subs_schema.sql`, `subs_generate.py` | The subscriptions schema and its generator |
| `ledger.py`, `oracle.py` | The generators' own record of events, and expected totals computed from it in Python |
| `check.py` | The same totals in separately written SQL, compared |
| `dump.sh`, `load.py`, `describe_check.py` | Dumps, a loader for a plain PostgreSQL 17, a check that the descriptions name real columns |

## Load

```bash
export PILOT_DIR=/path/outside/the/repo
python3 ../pg_scratch.py start $PILOT_DIR/pg --port 54337
python3 -I load.py --dumps $PILOT_DIR/dumps --host $PILOT_DIR/pg --port 54337
gunzip -k $PILOT_DIR/dumps/*_ledger.jsonl.gz
python3 check.py odoo $PILOT_DIR/dumps/pilot_odoo_ledger.jsonl --scratch $PILOT_DIR/pg --port 54337 --dbname pilot_odoo
python3 check.py subs $PILOT_DIR/dumps/pilot_subs_ledger.jsonl --scratch $PILOT_DIR/pg --port 54337 --dbname pilot_subs
```

## Build again

Needs docker, the images `odoo:19.0` and `postgres:17`, and about 3 GB.

```bash
PILOT_DIR=... ./run_odoo.sh                                # restartable: one commit per simulated day
python3 subs_generate.py --out $PILOT_DIR/data             # seconds
PILOT_DIR=... ./dump.sh
PILOT_DIR=... ./odoo_env.sh down                           # removes the containers, their volumes and the network
```

The ledger is the same on every run (one seed; compared on a second build for the first six weeks). The Odoo database is the
same in business content; tokens and password hashes differ.

## How the Odoo data is made

- **Everything goes through Odoo's ORM** in `odoo shell`: the methods behind its buttons (`action_confirm`, `button_validate`,
  `_create_invoices`, `action_post`, the payment, reversal and return wizards, `sync_from_ui` and session closing for the point of
  sale, `action_apply_inventory`). The scripts write to no table with SQL; they only run `ANALYZE`.
- **Dates are not backdated.** Odoo overwrites some of them with the current time (an order's `date_order` on confirmation, a
  stock move's `date`), and `create_date` cannot be set. So both containers run under `libfaketime` with one clock file, and the script
  moves the clock to each event before entering it. Bank transactions, supplier bills and late invoices do carry an earlier
  date than their entry, as they would in an office; those are ordinary fields.
- **The ledger** is written beside each call, from what the script intended: quantities, prices and rates multiplied out in `Decimal`. The
  figures Odoo arrives at are compared at once, and differences are written to `$PILOT_DIR/run/work/mismatch.log`, not corrected.
- **Odoo's rules the ledger had to learn**, from its source and from differences seen in trial runs: how it dates an entry
  for a closed month, how it converts tax when an invoice's date changes after it was made, how it splits a supplier bill into
  standard cost and price variance, and when it books exchange differences.
