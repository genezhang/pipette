# pipette-eval

Measures how reliably a model answers data questions by writing queries. A model is
shown a schema and a question, writes a query, the query is executed, and the result
is compared with the result of a hand-written gold query. If the query fails, the
model sees the error and may repair it, within a fixed turn budget.

The suite was written blind: the fixture, the questions and the harness were made
without reading the design of any query language other than SQL. A new language is
compared by adding an *arm* (a prompt and an executor), with no harness change.

Requirements: Python 3 (standard library only), `psql` on PATH, and a PostgreSQL
server: either a throwaway one this directory starts for you (needs `initdb` and
`pg_ctl`, found through `$PG_BIN`, PATH or `/usr/lib/postgresql/*/bin`), or any
PostgreSQL-compatible server you point it at.

## Contents

| Path | What |
|---|---|
| `fixture/build_fixture.py` | Generator (fixed seed) for the three files below |
| `fixture/schema.sql`, `fixture/data.sql` | The database: 11 tables, 17,945 rows |
| `fixture/schema.json` | Machine-readable schema that prompts are rendered from |
| `questions/traps.jsonl` | 63 trap questions in 29 categories |
| `questions/ordinary.jsonl` | 59 ordinary questions in 10 categories |
| `questions/src/*.py`, `questions/build.py` | Where the questions are authored; `build.py` writes the `.jsonl` |
| `pg_scratch.py` | Start/stop a throwaway PostgreSQL, load the fixture, connection flags |
| `verify_gold.py` | Checks the fixture and every gold, alternative and wrong query |
| `run_eval.py` | The harness |
| `selftest.py` | Offline tests of the harness |
| `scoring.py` | The result comparison rule |
| `bird/setup_bird.py`, `bird/build_bird.py` | The BIRD Mini-Dev benchmark as a question set (see *BIRD Mini-Dev*); its data is not in the repository |
| `arms/`, `prompts/`, `executors/` | The arms (plain SQL and Pipette variants), their prompts and executors |

## The fixture

A B2B company that sells hardware, software subscriptions and support: `regions`,
`employees` (self-referencing `manager_id`), `customers` (soft delete), `addresses`,
`categories` (self-referencing tree), `products`, `orders` (two foreign keys to
`addresses`: billing and shipping), `order_items`, `payments`, `subscriptions`,
`support_tickets`. Plain PostgreSQL: primary keys, foreign keys, NOT NULL and UNIQUE
only. There are no CHECK constraints, enums, arrays, JSON, extensions or procedures.
Legal values of low-cardinality text columns are documented in `schema.json` (and as
comments in `schema.sql`); `verify_gold.py` checks the data against them.

The data is built to make wrong queries give different answers: NULLs in columns that
get compared and aggregated, customers without orders, orders with several items and
several payments, orders with no items, ties in prices, counts and timestamps,
different customers with the same name, soft-deleted customers, empty categories and
an empty region, sales people who never sold, orders at 23:59:59 on the last day of a
month and at 00:00:00 on the first, drop-shipped orders. `build_fixture.py` has the
list of planted rows.

One business rule is part of the schema notes shown to every arm: a soft-deleted
customer is still a customer unless the question says otherwise.

## Load the fixture and verify the gold

```bash
S=/tmp/pipette-pg                      # any short path; a unix socket lives there
python3 verify_gold.py --scratch $S    # starts PostgreSQL in $S, loads, verifies, stops
```

or step by step, leaving the server up for later runs:

```bash
python3 pg_scratch.py start $S                 # initdb on first use; unix socket only, port 54329
python3 pg_scratch.py load --scratch $S        # creates database pipette_eval and loads the fixture
python3 verify_gold.py --scratch $S --keep
python3 pg_scratch.py stop $S
```

Another server: every script takes `--host --port --dbname --user` (defaults from
`PGHOST PGPORT PGDATABASE PGUSER`). `--host` is a TCP host or a socket directory.
`python3 pg_scratch.py load --host H --port P --dbname D --no-create-db` loads into
an existing database. Passwords go through `PGPASSWORD` or `~/.pgpass`.

`verify_gold.py` asserts, and exits non-zero otherwise:

- `schema.json` matches the loaded catalog, and enumerated columns hold only legal values;
- every `gold_sql` runs, gives the same result twice, and is non-empty;
- for every trap, `gold_sql_alt` (a second formulation written independently of the
  first) agrees with `gold_sql`;
- for every trap, `wrong_sql` runs and its result differs from gold on this fixture;
- at least 40 questions per set, and at most 4 traps per category.

## Question format

One JSON object per line:

| Field | Meaning |
|---|---|
| `id`, `category`, `difficulty` | `difficulty` is `easy`, `medium` or `hard` (the author's estimate) |
| `question` | What the model is asked. It names the columns to return and states any policy (ties, missing values) |
| `gold_sql` | The reference query |
| `ordered` | Whether row order is part of the answer |
| `trap`, `wrong_sql`, `gold_sql_alt` | Traps only: the pitfall, a plausible wrong query, and the second formulation |

To change a question, edit `questions/src/traps.py` or `ordinary.py`, run
`python3 questions/build.py`, then `verify_gold.py`.

## Run

Offline smoke test (no model; replays each question's gold query as the "reply"):

```bash
python3 run_eval.py --scratch $S --load --dry-run gold
python3 selftest.py --scratch $S
```

With a model (this spends money; start small):

```bash
python3 run_eval.py --scratch $S --backend claude-cli --limit 3
export ANTHROPIC_API_KEY=...
python3 run_eval.py --scratch $S --backend anthropic-api --arms sql_raw --sets traps --concurrency 8
```

Flags: `--arms a,b` `--sets traps,ordinary` (a name is `questions/<name>.jsonl` or
`<name>/questions.jsonl`, or give a path) `--categories a,b` (only those categories)
`--sample N` (a random sample of N questions of each set, drawn with `--seed`, spread
over the categories in proportion to their sizes) `--limit N` (first N questions of each
set, after the other two) `--max-turns N` (default 3, the same for every arm) `--concurrency N`
`--seed N` `--run-id ID` `--resume` (skip what `results/ID/records.jsonl` already
has; questions that hit a backend failure are retried) `--model ID` (default
`claude-sonnet-5-5`) `--statement-timeout-ms`.

`--seed` draws `--sample` and shuffles the order in which questions are run. No sampling seed or
temperature is sent: the Messages API takes no seed, and current models reject
non-default sampling parameters. Repeat a run to measure variance.

Output in `results/<run-id>/`: `records.jsonl` (one object per question and arm,
with every turn: the reply, the extracted query, the executor's status, the
diagnostic or the first 50 result rows, and whether it matched gold), `summary.json`
and `summary.md`.

### Model backends

- `claude-cli` runs `claude -p --model M --system-prompt S --tools "" --output-format json
  --no-session-persistence --strict-mcp-config --disable-slash-commands` with the
  prompt on stdin, in an empty temporary directory. `--claude-bare` adds `--bare`,
  which keeps hooks, CLAUDE.md and auto-memory out of the request but only
  authenticates with `ANTHROPIC_API_KEY`. Without `--bare`, user-level CLAUDE.md,
  memory and hooks may still be added to the request by the CLI; use `--claude-bare`
  or the API backend for a clean measurement. The CLI takes one prompt, so on a
  repair turn the transcript so far is sent as one tagged text rather than as
  separate messages.
- `anthropic-api` posts to the Messages API with `urllib` (`ANTHROPIC_API_KEY`;
  `ANTHROPIC_BASE_URL` and `ANTHROPIC_VERSION` override the endpoint and the
  `anthropic-version` header, default `2026-10-21`). It sends `model`, `max_tokens`,
  `system`, `messages`, and `output_config.effort` if `--effort` is given. Thinking
  is left at the model's default. Model fallback on refusal is deliberately not
  enabled: a reply from another model would be scored as this one's. A refusal is
  recorded as a harness error.
- `openai-compat` posts to an OpenAI-compatible `/v1/chat/completions` endpoint, such
  as llama.cpp's `llama-server` or vLLM: `--openai-base-url` (else `OPENAI_BASE_URL`,
  else `http://127.0.0.1:8080/v1`), a bearer key from `OPENAI_API_KEY` if set,
  `--temperature` (default 0, greedy), and `--extra-body` JSON merged into every request
  (a llama.cpp `grammar`, `chat_template_kwargs`). The system prompt is sent as a
  system message and repair turns as separate messages. Each reply records its wall
  time, for the cost measurements of a local model.
- `--db-user ROLE` (or `PIPETTE_EVAL_DB_USER`) runs every query, gold and model-written, as
  ROLE. Use `pipette_reader` (`python3 bird/setup_bird.py reader ROOT` creates it: login,
  not a superuser, read-only, member of `pg_read_all_data`). The executors wrap each query
  in a read-only transaction, but that alone does not stop a superuser's
  `COPY ... TO PROGRAM`, which runs a shell command on the server's machine. Runs before
  2026-12-12 used the connection's own (superuser) role.
- `replay` reads replies from `--replay-dir`: `<arm>/<id>.turn<N>.txt`, else
  `<id>.turn<N>.txt`, else for turn 1 `<id>.txt`.

### The loop

Per question and arm: the system prompt is the arm's template with the schema
rendered in; the user message is `Question: <question>`. The query is the last
fenced code block of the reply, or the whole reply if it has none. It goes to the
arm's executor. If the executor reports an error and turns remain, the arm's repair
message (default: the diagnostic, verbatim, and a request for a corrected query) is
sent back. A query that runs ends the loop: a wrong result is not shown to the
model.

## Scoring

Execution accuracy: the result equals the gold result, computed by running
`gold_sql` through `--gold-executor` at the start of the run.

- Column names are ignored.
- The result must have as many columns as gold. Every question says what to return,
  so an extra column is a mismatch.
- Column order is not significant: a result matches if some permutation of its
  columns equals gold. No question asks for a column order.
- Row order is significant only when the question has `ordered: true`; otherwise
  rows are compared as a multiset, so duplicates count.
- A question with `"compare": "set"` is compared as a set of rows instead: duplicates,
  row order and the number of rows do not count, only the distinct rows. This is BIRD's
  own rule, and its gold queries rely on it (34 of them return duplicate rows).
- A question with `"float_tolerance": T` treats a number within the relative distance T
  of a gold number as that number, unless both are printed as integers. Without it,
  6 decimal places is the rule below.
- Values: NULL equals only NULL. Anything that parses as a number is compared after
  rounding to 6 decimal places. `t`/`true`, `f`/`false` are booleans. A timestamp at
  midnight equals the bare date; zero fractional seconds and a zero UTC offset are ignored
  (SQLite prints `14:01:36.0` where PostgreSQL prints `14:01:36+00`). Other text must be equal after trimming.

Each question gets one outcome:

| Outcome | Meaning |
|---|---|
| `correct_first_try` | The first query ran and matched gold |
| `correct_after_repair` | An earlier query failed with an error; a later one ran and matched |
| `wrong_silent` | A query ran and returned a result that differs from gold. Nothing told the model, or would tell a user |
| `failed` | Still an error at the turn limit |

`harness_error` is recorded when the model backend itself failed (network, refusal,
missing replay file). It is not a model outcome, is left out of the rates, and is
shown as a separate count.

The summary gives, per arm and question set: the four rates, `correct_rate` (the
first two together), mean turns (model replies used), mean prompt and completion
size per question summed over its turns (tokens when the backend reports them for
every turn, otherwise characters; the `unit` column says which; prompt tokens
include cached ones), and the four counts per category.

## Add an arm

An arm is a JSON file in `arms/`:

```json
{
  "name": "my_lang",
  "description": "...",
  "system_prompt": "prompts/my_lang.md",
  "executor": ["python3", "executors/my_lang.py"],
  "schema_render": "outline"
}
```

- `system_prompt`: a template that must contain `{{SCHEMA}}`.
- `schema_render`: how the schema file (`fixture/schema.json`, or the one a question
  names in `schema`) is turned into text: `sql_ddl`
  (default), `outline` (a neutral list of tables and columns) or `json`. For
  anything else set `schema_render_command`, a command that reads `schema.json` on
  stdin and prints the text.
- `executor`: a command, run from this directory. It gets the model's query on stdin
  and the database connection in the `PG*` environment (plus
  `PIPETTE_EVAL_STATEMENT_TIMEOUT_MS`, and `PIPETTE_EVAL_SCHEMA`, the absolute path of
  the question's schema file, when the question names one), and prints one JSON object:
  `{"status": "ok", "columns": [...], "rows": [[...]], "notes": [...]}` or
  `{"status": "error", "diagnostic": "..."}`. Cells are strings as the database
  prints them, or `null`. The diagnostic is what the model sees on a repair turn.
- An executor may add `"feedback": {"kind": ..., "notes": [...]}` to an `ok` answer
  that looks like nothing matched. With `empty_feedback` set, the arm's one
  empty-result turn then also fires for it, with the notes under "What the data
  says". `pipette_run.py` sets it from the runner's observations: an answer of one row
  of zeros and nulls (`zero_answer`), a column null in every row (`null_column`), a numeric
  column that is 0 or null in every one of several rows (`zero_column`), or a filter value the column does not hold but another place does (`value_elsewhere`);
  the notes add where the program's literals and ranges are in the data.
- Optional: `repair_template` (text containing `{{DIAGNOSTIC}}`) and `env` (extra
  environment for the executor; setting `PGHOST`/`PGPORT` there points one arm at a
  different server while gold still runs on the main connection).

Then `python3 run_eval.py --arms sql_raw,my_lang ...`. Expected results always come
from `gold_sql`, so the arm's executor must return values in a form the scoring
rules above treat as equal.

The shipped arms are `sql_raw` (schema and question; errors verbatim) and
`sql_checklist` (the same, plus a list of 18 common SQL mistakes in the system
prompt). Both use `executors/sql_psql.py`, which runs one statement inside
`BEGIN TRANSACTION READ ONLY` with a statement timeout and refuses a second
statement or a psql backslash command.

## BIRD Mini-Dev

[BIRD Mini-Dev](https://github.com/bird-bench/mini_dev) (500 questions over 11
databases, PostgreSQL edition) runs as the question set `bird`. BIRD is licensed
CC BY-SA 4.0. Nothing of it is in this repository: `bird/schemas/`,
`bird/questions.jsonl`, `bird/excluded.jsonl`, `bird/gold_check.jsonl` and
`bird/report.json` are generated from your download and are in `.gitignore`. Do not
commit them.

```bash
B=/some/dir/with/4GB                  # the server's data (B/pg) and socket (B/sock); keep the path short
M=/path/to/minidev                    # the unpacked download: M/MINIDEV, M/MINIDEV_postgresql
python3 bird/setup_bird.py load $B $M/MINIDEV_postgresql/BIRD_dev.sql   # initdb, start, load, ANALYZE (~75 s)
eval "$(python3 bird/setup_bird.py env $B)"                             # PGHOST, PGPORT=54330, PGDATABASE=bird
python3 bird/build_bird.py --minidev $M/MINIDEV                         # schemas, questions, report (~90 s)
python3 run_eval.py --dry-run gold --sets bird --arms sql_raw           # must score 100%
python3 run_eval.py --sets bird --arms sql_raw,pipette --categories financial,toxicology --sample 20 --seed 1
python3 bird/setup_bird.py stop $B    # and `start $B` again later
```

- **One database, eleven schemas.** The dump puts every BIRD database's tables in one
  PostgreSQL schema (`public`; no two databases share a table name). `build_bird.py`
  writes one schema file per `db_id` from the loaded catalog, restricted to that
  database's tables (`dev_tables.json` says which), and each question carries
  `"schema": "bird/schemas/<db_id>.json"`. The prompt is rendered from that file, and
  the executor is given its path in `PIPETTE_EVAL_SCHEMA`. Nothing stops a query from
  reading another database's tables; the prompt just does not show them.
- **What a schema file holds.** Names as PostgreSQL has them (the port lower-cased
  most of them; a name that needs double quotes also has `sql_name`, which the SQL
  renderers print), types, nullability, primary keys, unique indexes and foreign keys
  as the dump declares them, column descriptions from BIRD's `database_description`
  CSVs (description and value description, cut at 300 characters), and `values` for a
  text column with at most 12 distinct values over at least twice as many rows.
- **Questions.** `question` is BIRD's question followed by `Hint: <evidence>`;
  `category` is the `db_id`; `compare` is `set`; `float_tolerance` is 1e-5
  (`--float-tolerance 0` to leave it out). A question is left out, and written to
  `excluded.jsonl` with the reason, when its gold query fails through the SQL executor
  (which refuses more than 20,000 rows), times out (30 s), returns no rows, or returns
  different rows when run again (once more, and once without parallel workers).
- **Why a tolerance.** The port stores decimals as `real` (float4). A sum over them
  carries 6-7 significant digits and depends on the order of summation, so the same
  total written with `numeric` differs from gold far above the 6th decimal place
  (402524570.02 against 402524570.42), and one gold query returns a different number
  under a parallel plan. With the default rule 4 of the 91 gold queries that cast to
  `REAL` stop matching themselves when the cast is changed to `NUMERIC`; with the
  tolerance all 91 match.
- **The Pipette arm.** `executors/pipette_catalog.py` names the relationships of a
  table whose default names would collide (two foreign keys to one table whose columns
  do not end in `_id`), since the tool rejects such a catalog.

## Held-out sets, LiveSQLBench and small-model training

These sets were added to test small models trained on Pipette and on SQL
(`docs/design/pipette_small_model.md`). Each script's docstring has the details.

- **BIRD train and dev without Mini-Dev.** `bird/convert_sqlite.py` loads BIRD's SQLite
  databases into PostgreSQL, one database each, following the conventions of BIRD's own
  PostgreSQL edition. `bird/build_split.py` writes the question sets: `--split train` for
  training (`bird/train/`), and dev with `--exclude-minidev` for the held-out set
  `bird/devx/` (977 questions). Gold answers come from BIRD's gold SQL run on the original
  SQLite files. All of it is generated and ignored by git.
- **LiveSQLBench-Base-Full v1** (SELECT tasks only). `livesql/load.py` loads the
  benchmark's PostgreSQL dumps; `livesql/build_questions.py` writes the question sets. The
  ground truth is not public: the benchmark's authors send it on request. Neither it nor
  anything derived from it (questions, gold rows, hints) is in this repository, and
  `livesql/data/` is ignored. `livesql/split.json` fixes a dev/test split by database
  (11 and 11, by a hash of the name); the test half is for final results only. The dataset
  card gives its licence as CC BY-SA 4.0 (CC BY 4.0 in its metadata).
- **Training data.** `train/gen_coverage.py` asks a teacher model for questions on query
  patterns BIRD's train split rarely has. A teacher run of `run_eval.py` on the training
  questions (arms `sql_checks` and `pipette_conv`) gives the conversations;
  `train/export_sft.py` turns them into training sets on the same questions for every arm,
  optionally adding the trained model's own runs (`--sql-self`, `--pipette-self`): correct
  answers for questions the teacher missed, and repairs of the model's own refused programs.
  `train/recheck.py` replays a teacher's captured conversations through a newer compiler,
  without calling the model.
- **Ambiguity set.** `train/gen_ambiguity.py` asks a model for questions on BIRD's training
  databases that have two reasonable readings with different answers, and for as many clear
  controls (`docs/design/fork_and_save.md` §5). A run on them records which intended readings its
  `readings` answers cover, and `ambiguity_report.py` reports flagged, covered and false-flag
  rates. Output in `bird/ambiguity/` (ignored by git).
- **JSON training databases.** BIRD has no JSON. `train/json_repack.py` copies BIRD's training
  databases (`bt_<db>` -> `bt_<db>_j`, by `CREATE DATABASE ... TEMPLATE`; the originals are not
  touched) and moves groups of non-key columns of a few tables into 1-3 jsonb columns each, keyed by
  the column names, sometimes nested one level (`figures.population.total`), a null as a missing key,
  some numbers stored as strings. The data is the same, so the gold rows of the training questions
  still hold; it checks this per table (rebuilt from the json paths, the rows equal the original's) and
  per question, as `pipette_reader` (the gold query, with each repacked table replaced by that rebuild,
  gives the gold rows on the new database, also with every LIMIT keeping its ties), and drops every
  question that fails, with the reason in `dropped.jsonl`. Keys, foreign keys, indexed, joined-on
  and nearly empty columns stay plain. Each new database gets a schema file whose
  json columns carry their structure (`pipette catalog --merge`) and a description listing their keys
  with the original columns' descriptions; questions name the new database and schema, and list the
  paths their gold query names (`json_paths`). Output in `bird/train_json/` (ignored by git):

  ```bash
  eval "$(python3 bird/setup_bird.py env ROOT)"
  python3 -I train/json_repack.py --questions bird/train/questions.jsonl --out bird/train_json \
      --pipette-bin /path/to/pipette [--dbs movies_4,hockey] [--seed 1] [--recreate]
  python3 run_eval.py --sets bird/train_json/questions.jsonl ...
  ```

  Databases over `--max-db-mb` (default 2000) are skipped. A database from the same plan is reused;
  `--recreate` rebuilds one whose plan changed, `--rebuild` all; `--drop` removes the copies.
- **Training and serving.** `train/sft.py` (LoRA fine-tuning, thinking off as in
  evaluation), `train/merge_lora.py` (merge for GGUF conversion). The trained arms
  (`trained_sql`, `trained_pipette`, `trained_sql_checks`) give the model only the schema
  and the question, and run through `--backend openai-compat` against a local server; pass
  `--extra-body '{"chat_template_kwargs":{"enable_thinking":false}}'` for a Qwen3.5 or Qwen4 model.
  Results: `results/2026-12-16-small-model/` (Qwen3.5-4B), `results/2026-12-22-qwen4-35b/`.

## What was verified, and what was not

Verified on PostgreSQL 17:

- `verify_gold.py` passes: all 122 gold queries run, are deterministic and non-empty;
  all 63 alternative formulations agree with gold; all 63 wrong queries differ from gold.
- `selftest.py` passes (13 tests): generated files are reproducible; scoring rules; ambiguity coverage and generation;
  executor guards; a question's own schema reaches the prompt and the executor; `--dry-run gold` scores 100% `correct_first_try` on both sets and
  both arms; `--dry-run wrong` scores 0% correct on traps; the repair loop, the turn
  limit, `--resume`; the `claude-cli` backend against a fake `claude` script and the
  `anthropic-api` and `openai-compat` backends against local stub servers.

Not verified:

- The runs under `results/` used the `claude-cli` backend (Claude models) and `openai-compat`
  (Qwen models on llama.cpp); the `anthropic-api` backend has only been run against a local stub
  server.
- A summary does not record `--claude-bare`, `--effort` or extra CLI arguments.
- Whether the questions separate models, or arms. The trap list comes from the
  author's knowledge of where text-to-SQL goes wrong, not from observed failures.
- The gold audit compares two formulations by the same author. It catches slips in
  writing a query, not a shared misreading of a question. It found no disagreement.
  The ordinary questions have a single formulation.
- Each trap is shown to bite for one wrong query, on this data. A different wrong
  query for the same pitfall may happen to give the right answer.
- Only PostgreSQL 17 was used. The fixture avoids non-standard DDL, but the gold
  queries use PostgreSQL features (`FILTER`, `DISTINCT ON`, `generate_series`,
  `make_date`, `IS DISTINCT FROM`, recursive CTEs), so the main connection should
  be PostgreSQL even when an arm runs on another engine (see `env` above).
- `sql_psql.py` splits statements with a small scanner that does not understand
  backslash escapes inside `E'...'` strings; such a query can be rejected.

## Known limitations

- A record stores the first 50 rows of an answer (`row_count` has the size). Scoring in
  `run_eval.py` uses all rows; anything that re-scores records must run the query again, as
  `bird/rescore_verified.py` does. `bird/rescore_column_tolerant.py` does not, and is kept only as
  the record of a rough check.
- The empty-result turn (`empty_feedback`) also fires on a single all-NULL row (and, for the
  Pipette executor, on the answers listed under "Add an arm"). Where that is the
  right answer (two BIRD questions) the model is asked to reconsider a correct answer: if it changes
  it, the question is scored wrong, and if it repeats it, `correct_after_repair`.
- Above 20,000 rows the SQL executor reports an error (and the model gets a turn), while the Pipette
  executor returns the first 20,000 rows as the result. Seen on one BIRD question, wrong either way.
- A database connection failure is scored as a model failure, not a `harness_error`.
- With a float tolerance, a value of 100,000 or more matches its integer part.
- Scoring allows any column order and normalises numbers, which is more lenient than BIRD's own
  execution accuracy: these numbers are not comparable with its leaderboard.

