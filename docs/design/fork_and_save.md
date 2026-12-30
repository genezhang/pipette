# Forks, readings and saved results

Status: proposal, 2026-12-16. F1 (`fork` and `readings`) is implemented as described in §2 and
§3, except that the sort order before a fork carries into a branch only as it would in the
written-out pipeline, and readings are always compared as bags. The rest is not implemented.

Two additions, in this order:

1. **`fork` and `readings`**: one pipeline continues along several paths in one program, run on
   one snapshot. `readings` is the case where the paths are different readings of the same
   question: the runner compares their answers and says whether the choice matters on this data.
2. **`save`**: a result an agent keeps for later programs in the same session, carrying what the
   compiler knows about it (keys, nullability, relationships), so the checks keep working on it.

## 1. Why

**Ambiguity is a loss no check catches.** In the frontier runs, most of the BIRD questions that
only Pipette missed came down to a choice of meaning: "patients with a lab result above X" counted
as patients or as joined lab rows. Two independent blind audits of BIRD Mini-Dev judged 63 of its
495 gold answers wrong, and 24 of the 4B model's 107 losses to SQL were classed as benchmark
artifacts, debatable gold among them. A model asked for one answer has to guess which reading is
meant. A program can do better: run both readings and report whether they differ on the data.

**Agents explore in steps, and each step resends the whole pipeline.** An agent that finds the
paid orders, inspects them, then breaks them down two ways writes the first pipeline three
times, and the database computes it three times. SQL's answer is a temporary table, which loses
every constraint: no key, no foreign key, no knowledge of which columns can be null. A
temp table built from `orders` no longer tells a checker that joining it to `customers` is
many-to-one.

## 2. `fork`

```
orders
| filter status = 'paid'
| fork by_customer = (group customer_id : n = count() | take 5 by n desc ties: keep),
       by_region   = (group customer.region : revenue = sum(total))
```

- A branch is a sequence of stages, without a source: its input is the pipeline before `fork`.
- `fork` is the last stage. A program with a fork has one named result per branch instead of one
  result. Branch names follow the rules of `let` names.
- Everything the compiler knows about the input (keys, nullability, relationships, the sort
  order) holds at the start of every branch, so each branch is checked as if it were written out
  in full. Probes run per branch.
- `fork` is sugar: it is the same as `let input = <pipeline before fork>` followed by one output
  pipeline per branch. The new part is the output, not the compiler's model of relations.

### Execution

The runner already runs a program's probes and its SQL in one read-only snapshot. A forked
program runs every branch in that snapshot, one statement per branch, each with the shared
prefix as a CTE. A read-only transaction cannot create a temporary table, so the prefix is
recomputed per branch; a session (§5) can materialize it instead,
and §4.1 shares it between readings.

Output: `results` is a map from branch name to what a single program returns today (columns,
rows, observations), and `failures` names the branch a failed check belongs to. A failed check
in one branch withholds that branch's rows only.

### Limits in the first version

- At most 4 branches; no fork inside a branch, a `let`, or a sub-pipeline.
- The library and CLI return all branches; the evaluation harness scores the branch the question
  asks for, by name (§6).

## 3. `readings`

```
patients
| readings
    per_patient = (filter has(lab_results where igg > 2000) | group : n = count()),
    per_result  = (join lab_results | filter lab_results.igg > 2000 | group : n = count())
```

`readings` is `fork` with one more rule: every branch must produce the same columns (names and
compatible types), because every branch answers the same question. The first branch is the
primary reading.

The runner compares the answers, as bags unless every branch ends in a `sort` or a `take ... by`
with the same keys, and reports one of:

- **`agree`**: every reading gives the same rows on this data. The answer is the primary
  reading's, with an observation that the readings agree. The ambiguity did not matter here.
- **`differ`**: the answers differ. The output keeps every reading and adds a short difference:
  row counts, and up to 5 rows present in one reading and not another. The caller decides:
  an agent can ask the user, state both, or apply a convention it was given.

A program that returns `differ` is not an error, and the runner does not choose. Choosing would
be the silent default the language exists to remove.

### What it does not do

- It does not find the ambiguity. The model has to notice that a question has two readings and
  write both; training teaches it when (§6). A checker rule that proposes readings (for example,
  a count after a to-many join: count the entity or the joined rows) is a later step.
- `agree` holds for this data only. It is reported as an observation, not as proof that the
  readings are equivalent.

## 4. The cost of readings

Status: proposal, 2026-12-17, updated 2026-12-30 for what has been built since; not implemented.

As built, every reading runs in full, each with its own data checks: two readings cost two
queries and their probes. On a test database that is invisible; on a warehouse a reading can scan
terabytes. The cost has to be bounded without bringing back the silent guess: a reading may be
computed more cheaply, approximately, or not at all, but never dropped without saying so. Four
layers, cheapest first, then a way to stop paying for the same ambiguity twice.

The model's part does not change: it writes the readings it sees, most likely first. It does not
decide on cost; it cannot see the data volume, and a model that leaves out expensive readings
would be guessing again.

### 4.1 Share the work

Readings usually differ only at the end: count the entities or the rows, include nulls or not,
one date window or another. The compiler knows where the branches split, so the runner need not
repeat the shared part.

- **Fused aggregates.** When every reading, after the shared pipeline, is zero or more `filter`
  stages and then a `group` with the same keys, the readings become one query with one scan: each
  reading's aggregates are wrapped in `FILTER (WHERE <its filters>)`, and a reading's group
  exists only where `count(*) FILTER (WHERE <its filters>) > 0`, so that groups a reading's filter
  empties are still missing from its answer, as they would be when run alone. Example: "how many
  customers, or how many orders" becomes `SELECT count(DISTINCT c.id), count(o.id) FROM ...`.
  On a column store a second aggregate over the same scan costs little.
- **One statement for the rest.** Readings return the same columns (§3), so any readings can run
  as one statement: the shared part as `WITH input AS MATERIALIZED (...)`, then each reading over
  `input`, joined by `UNION ALL` with a column naming the reading. The shared part is computed
  once; the runner splits the rows by that column. A fork's branches have different columns and
  cannot be combined this way; in a session (§5) the shared part can be a temporary table.
- The data checks of the shared part run once, not once per reading.

Fusion is chosen by the compiler and changes no answer: the fused statement's rows, split by
reading, are the rows each reading returns when run alone (a test runs both and compares).

### 4.2 A budget in seconds, enforced by the engine

A planner's cost units or a scan's bytes do not convert to time by any fixed rate: the rate
depends on the engine, the hardware, the cache and the load, and the estimate itself can be wrong
by orders of magnitude when the planner misjudges a join. So the budget is in the unit the caller
cares about, and the engine enforces it.

- **The unit.** `pipette run --budget 30s` (the library's `RunOptions::budget`) bounds the
  wall time the program may spend, probes included. Where a warehouse bills by bytes scanned
  (BigQuery), `--budget-bytes` bounds the bytes instead: there the dry run's byte count is exact
  and is what costs money. There is no default budget: without one, everything runs, as today.
- **Enforcement.** Each statement runs under a statement timeout equal to the budget that
  remains. A statement that would overrun is stopped at the budget, never predicted to overrun:
  the waste is bounded by the budget, and the reading falls to the next layer (§4.3, §4.4).
  The data checks keep their own limits (`--probe-timeout-ms`, `--optional-probe-timeout-ms`);
  the shorter of the two applies.
- **Prediction, learned from measured runs.** To choose up front (run a reading in full, sample
  it, or report it not run), the runner predicts each statement's time from the engine's estimate
  (`Database::estimate`: `EXPLAIN` cost and rows, a dry run's bytes). The conversion is learned,
  not set: every statement the runner executes records (estimate, actual time), and a fit per
  database, with the engine's as a fallback, predicts a high percentile of the time (the 90th),
  not the mean, so that a reading likely to hit the timeout is sampled before it is started.
  Until a database has enough measured statements, there is no prediction and the timeout alone
  governs. The measurements are kept by the session (§5) or the MCP tool's store, per database.

With a budget:

1. The primary reading and the shared part, with their data checks, run first. If the budget runs
   out before they finish, the status is `over_budget`, with what ran and each statement's
   estimate: the caller can raise the budget, or the agent can ask the user before spending.
2. The other readings follow in order, each under the budget that remains: in full when the
   prediction fits (or there is no prediction), otherwise as the next layer says.
3. A data check that does not fit is never skipped silently. A check that only reports (an
   observation) is skipped with a `probe_skipped` note, as a check that errs is today. A check
   that can withhold the answer makes the whole run `over_budget`, unless the caller passed
   `--allow-unchecked`, in which case the answer is returned marked `unchecked` with the check
   named.

The run output records each statement's estimate, its predicted time and its actual time
(`cost`), with or without a budget, which is also what the fit learns from.

### 4.3 Find out cheaply whether the readings differ

To decide whether the user must choose, the runner needs to know whether the readings differ, not
their exact answers. A reading whose answer is an aggregate (it ends in a `group`, or in a
`derive` of aggregates over the whole input) and that does not fit the budget in full can run on
a sample:
`TABLESAMPLE SYSTEM (p) REPEATABLE (seed)` on the largest table the readings scan, with the same
sample for the primary reading, so that the two are compared on the same rows. `p` is chosen so
the sampled estimate fits the remaining budget.

- If the sampled answers differ, the verdict is `differ_sampled`: the primary reading's exact
  answer, and the sampled answers of both, marked as from a `p`% sample and not scaled (a distinct
  count does not scale with the sample). The agent can say "about 55 customers or about 80
  orders; which did you mean?", and the exact query runs only for the reading chosen.
- If they agree on the sample, the verdict is `agree_sampled`: the primary reading's exact answer,
  with a note that the other reading agreed on a sample. A difference confined to rows the sample
  missed is possible, and the note says so.
- Sampling applies to aggregate readings only. A reading that lists rows (a `take ... by`, a
  filter and `keep`) would return different rows on a sample for reasons unrelated to the
  ambiguity, so it runs in full or is reported not run. A fork's branches are answers, which a
  sample would change, so they are never sampled.

### 4.4 Report what did not run

A reading that fits neither in full nor on a sample is reported as not run, with its estimate:

```json
"readings": {
  "verdict": "incomplete",
  "primary": "per_customer",
  "counts": [{"name": "per_customer", "rows": 1}, {"name": "per_order", "rows": null}],
  "not_run": [{"name": "per_order",
               "estimate": {"cost": 4.1e7, "rows": 3.2e8, "predicted_seconds_p90": 240},
               "why": "predicted 240 s at the 90th percentile; 22 s of the 30 s budget remained"}]
}
```

The agent can then ask before spending: "This could also mean orders, which would take about
four minutes. Run it?" Each statement's estimate and actual time are in the output (`cost` per branch
and per probe) whether or not a budget was set.

### 4.5 Remember the choice

When a user chooses a reading, the choice can be kept as a definition in the catalog, scoped to
the database: "'revenue' means `payment.amount`", "'last year' means the calendar year",
"'customers who ordered' counts customers". The schema text a model sees (`pipette describe`)
lists the definitions, so the next question that uses the phrase has one reading and nothing
extra runs. The catalog has a place for these since `catalog_definitions.md` (built): a named entry in
`definitions` with `says`, `also_called` and its query. They are text for the model, and the compiler
enforces none of them. What is missing is the step from a chosen reading to such an entry: a catalog
operation of the MCP tool (S2) or a `pipette define` command. In a warehouse, where the
same questions recur, this is likely where most of the saving lies.

### 4.6 Measuring it

A first measurement, 2026-12-17: the 1,567 reference queries of the coverage set on the 69 BIRD
training databases (PostgreSQL 17, one machine, no other load), each run twice with `EXPLAIN
ANALYZE`, timing the second run. Execution times ran from under 2 ms (median) to 15 s.

| Signal | Result |
|---|---|
| Planner cost against time, log-log correlation, all databases | 0.96 |
| Milliseconds per cost unit, 10th to 90th percentile | 0.002 to 0.027 (13x apart) |
| One fit for all databases: actual / predicted, 10th to 90th percentile | 0.48x to 2.4x |
| A fit per database (68 with 15+ queries): actual / predicted, 10th to 90th percentile | 0.57x to 1.8x |
| The 176 queries over 100 ms: median rank of their planner cost | 94th percentile |
| First run against second (cold cache against warm), 90th percentile | 14.9x |

So on one machine with fresh statistics the planner ranks queries well, and a fitted conversion
is within about 2x for 80% of queries; no fixed rate is (13x spread). The largest error is the
cache: a cold first run took up to 15 times as long. A prediction therefore needs a per-database
fit and a margin for the cache, and the timeout stays the hard stop. These databases are small
and their statistics fresh; a warehouse, a loaded server and stale statistics are where C5 must
check whether this holds.

The databases used so far are too small to show any of this. The evaluation needs one large
fact table (a BIRD training database scaled to tens of millions of rows, or TPC-H at scale 10)
and ambiguous questions over it, and records per run: each statement's estimate and actual time,
which layer each reading went through, and the verdicts. Two questions to answer: how much fusion
and the shared statement save against running readings alone, and how often a sampled verdict
disagrees with the exact one.

## 5. `save`

```
save paid = orders | filter status = 'paid' and placed_at in last(90d)
```

A later program in the same session uses `paid` as a source:

```
paid | join customer | group customer.region : revenue = sum(total)
```

### Sessions

`save` needs a session: one database connection held by the runner across programs (the
MCP tool's natural shape, and a `pipette session` command for the CLI). The library gets a
`Session` with `run(text)`. A program without `save` runs exactly as today.

A saved result is a temporary table, created in its own short writable transaction (`CREATE
TEMP TABLE ... AS`). A read-only database role can do this: PostgreSQL grants `TEMPORARY` to
`PUBLIC` by default, and temporary tables do not touch the user's tables. A role without it gets
a clear error naming the privilege.

### What a saved result keeps

The session catalog records, for each saved result:

| Fact | Source | Used by |
|---|---|---|
| Columns and types | the compiled program | name and type checks |
| Keys | the compiler's key tracking, verified by a probe at save time | fan-out, tie and `distinct` checks |
| Nullability | measured at save time (null count per column) | the null rule |
| Relationships | a column that kept a base table's key or foreign key keeps the relationship | `join customer` on a saved result |
| Provenance | the program text, the snapshot time, the row count | staleness reports, audit |

Measured facts are better than declared ones here: the null counts and the key are true of the
saved rows, not just of the base tables' constraints.

### Staleness

A saved result is a snapshot of its moment; later programs run on later snapshots. Mixing a saved
result with live tables is allowed and reported: each program that reads a saved result gets an
observation with its age. `refresh paid` re-runs the saved program; `drop paid` removes it.
Detecting whether the base tables actually changed is left out of the first version.

### Names and limits

- A saved name may not equal a table or relationship name in the catalog; the error says so.
  (Shadowing a table would make a name mean two things, which the design rules out.)
- Size cap per saved result (default 1,000,000 rows) and per session; over the cap, `save`
  fails with the row count.
- Saved results end with the session. Nothing is written to the user's schema.

## 6. Evaluation and training

BIRD cannot measure either feature, since it scores one answer per question.

**Readings.** An ambiguity set, built from BIRD's training split and our own suite (never from
the test sets): questions with two readings that give different answers on the data, written by
a person or a model that has not seen this note, plus as many unambiguous controls. Metrics:

- flagged: the share of ambiguous questions answered with `readings` that `differ`;
- false flags: the share of controls answered with `readings` at all;
- primary accuracy: the primary reading's score against a fixed convention, so single-answer
  results stay comparable with earlier runs.

**Saved results.** Multi-step tasks (3 to 5 programs, each building on the last) from the same
databases. Metrics: final-answer accuracy, total prompt and output tokens, and database time,
against the same tasks done with full pipelines and with SQL temp tables.

**Training.** A small model needs examples of both. They come from a teacher run on the
training questions: the teacher is told when to write readings (on questions it judges
ambiguous) and how to build on saved results. This needs a teacher (Sonnet, or a local model)
and is planned with the next teacher run.

## 7. Phasing

| Step | Work |
|---|---|
| F1 | `fork` and `readings` in the parser, checker and runner; JSON output with `results`, `agree`/`differ` and the difference |
| F2 | The ambiguity set and harness support (score by branch, flag metrics) |
| C1 | Shared work for readings (§4.1): fused aggregates and the one-statement form, each tested against the readings run alone |
| C2 | The budget (§4.2, §4.4): `--budget` in seconds enforced by timeouts, `--budget-bytes`, `over_budget`, `not_run`, `cost` (estimate, prediction, actual) in the output; the learned prediction |
| C3 | Sampled verdicts for aggregate readings (§4.3) |
| C4 | Remembered definitions (§4.5), with S2 |
| C5 | The large fixture and the cost measurements (§4.6) |
| S1 | Sessions in the library and a `pipette session` command; `save`, `refresh`, `drop`; the session catalog |
| S2 | The MCP tool (sessions are its natural shape) |
| T1 | Teacher data for both, then the next small-model training round |

F1 and F2 come first because they address losses we have measured. C1 and C2 come before any
use of readings on a warehouse; C1 changes no answer and C2 makes skipping explicit.

## 8. Open questions

1. **Readings and the primary answer in evaluation.** Scoring the primary reading keeps results
   comparable, but rewards guessing the benchmark's convention. Report both, and decide which
   leads once the ambiguity set exists.
2. **How a caller asks the user.** `differ` gives the caller what it needs to ask; the MCP tool
   could return it as a structured choice. Out of scope until S2.
3. **Readings over more than the final stage.** Two readings often share most of the pipeline.
   The proposed form repeats the shared part per branch; a `fork` before `readings` would avoid
   that, but nested forks are excluded from the first version.
4. **Materializing a fork's prefix.** In a session the shared prefix could be a temporary table
   for the duration of the program. Worth it only when the prefix is expensive; measure first.
5. **The fit.** How many measured statements a database needs before its prediction is used, and
   which features beyond the planner's cost and rows are worth having (the tables' sizes, the
   number of joins), is for C5's data to settle. (Settled 2026-12-17: the budget is in seconds,
   enforced by the statement timeout, with bytes for byte-billed warehouses; sampled verdicts
   are for aggregate readings only.)
