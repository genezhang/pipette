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
and §4.1 shares it between readings that end in the same `group`.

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

Status: proposal, 2026-12-17, revised 2026-12-30 after a review; not implemented.

As built, every reading runs in full, each with its own data checks: two readings cost two
queries and their probes. On a test database that is invisible; on a warehouse a reading can scan
terabytes. The cost has to be bounded without bringing back the silent guess: a reading may be
computed more cheaply, approximately, or not at all, but never dropped without saying so.

The model's part does not change: it writes the readings it sees, most likely first. It does not
decide on cost; it cannot see the data volume, and a model that leaves out expensive readings
would be guessing again.

### 4.1 Share the work

Readings often differ only at the end: count one thing or another, one date window or another.
Where every reading, after the shared pipeline, is zero or more `filter` stages and then one last
`group` with the same keys, the readings can become one query with one scan. For `orders | readings
paid = (filter status = 'paid' | group day : v = sum(total)), all = (group day : v = sum(total))`:

```sql
SELECT day,
       sum(total) FILTER (WHERE status = 'paid'), count(*) FILTER (WHERE status = 'paid'),
       sum(total), count(*)
FROM orders GROUP BY day
```

The readings of §3 cannot be fused: one has a join that the other lacks.

It has to give each reading the rows it gives when run alone, so:

- **Groups.** With keys, a reading has a group only where its own `count(*) FILTER (...)` is above
  zero. A `group` with no keys always gives one row, also over no rows, and keeps it.
- **Rows no reading wants.** The query gets `WHERE f1 OR f2 OR ...`, the readings' filters, unless
  one reading has none. Without it a key such as `round(100 / total)` can fail on a row that every
  reading leaves out, and an index or a partition could not be used.
- **The same keys** means the same expressions and the same handling of nulls. A condition that a
  key brings along (`nulls: drop`, a key through a relationship) counts as one of the reading's
  filters.
- **Checks.** Only checks with the same SQL run once. The others run per reading, as now.
- **Errors.** In one query an error in one reading loses them all. When the fused query fails, the
  readings run one by one as today, and only the one at fault is withheld. Each reading's checks run
  before the fused query, and a reading whose check fails is left out of it.

A test runs fused and separate forms and compares them, with empty inputs, groups that a filter
empties, null keys, and a reading that fails. Sums of floats may differ in the last digits.

**It is used only where it is cheaper.** `FILTER (WHERE EXISTS ...)` can run a subquery per row
where `WHERE EXISTS` is a hash join, and two narrow windows far apart can be cheaper as two scans.
So the engine's estimates of both forms are compared, and without estimates nothing is fused. With
a budget (§4.2) the primary reading no longer comes first, so it is protected: nothing is fused
without a prediction, the fused query and the later readings' checks must be predicted to fit in half
of what remains, and they are stopped there, which leaves the other half to run the primary reading alone.

**One statement for other readings was considered and dropped:** the shared part as a `MATERIALIZED`
CTE and the readings joined by `UNION ALL`. The union can turn an exact `numeric` into a float when
another reading's column is one, pairs columns by position where readings are compared by name, does
not promise a reading's order, and shares every error. The CTE also keeps filters from reaching the
scan. In a session (§5) the shared part can be a temporary table. That keeps types, names, order and
errors apart, but it too copies the whole shared part before any reading's filter applies, so it pays
only where the shared part is small beside the tables it reads.

### 4.2 A budget in seconds, enforced by the engine

A planner's cost units or a scan's bytes do not convert to time by any fixed rate: the rate
depends on the engine, the hardware, the cache and the load, and the estimate itself can be wrong
by orders of magnitude when the planner misjudges a join. So the budget is in the unit the caller
cares about, and the engine enforces it.

- **The unit.** `pipette run --budget 30s` (a new `RunOptions::budget`) bounds the time the program
  may take in the database, probes included. Where a warehouse bills by bytes scanned,
  `--budget-bytes` bounds these instead, with the engine's own limit where it has one
  (`maximumBytesBilled` on BigQuery; a dry run there estimates the bytes and says how exact the
  estimate is). There is no default budget: without one, everything runs, as today.
- **Enforcement.** Each reading, its checks and its query together, gets a deadline when it starts:
  for the primary the end of the budget, for every later one half of what then remains, so that
  something is left for a sample (§4.3) or the next reading. Each statement runs under a statement
  timeout equal to the time left until that deadline. When less than a second is left, nothing more is
  started. (`statement_timeout = 0` means no limit, so a remainder must never be rounded to it.)
- **Prediction, learned from measured runs.** To choose beforehand, the runner predicts each
  statement's time from the engine's estimate (a new `Database::estimate`: the plan's cost and rows,
  or a dry run's bytes). The conversion is learned: every statement records its estimate and its
  time, and a fit per database predicts a high percentile (the 90th), not the mean. A statement
  that was stopped is kept as "at least this long"; leaving it out would remove the slowest cases.
  Until a database has enough measured statements there is no prediction, and the timeout alone
  governs. The measurements need a place that outlives a run, a file named by the caller at first,
  later the MCP tool's store.

**What happens to the checks.** Today a Pipette program's ordinary checks have no time limit of
their own, but for the separate tie check of a `take` with no rule (`--probe-timeout-ms`; past it the
answer is withheld). The `optional` ones have `--optional-probe-timeout-ms` and are skipped with a
`probe_skipped` note when they exceed it. With a budget:

1. The primary reading and its checks run first, unless the readings are fused (§4.1). If they do not finish, the status is
   `over_budget`, with what ran and each statement's estimate: the caller can raise the budget, or
   the agent can ask the user before spending.
2. An `optional` check is skipped with its note, as today, also when it is one that could have
   withheld the answer. So is a check that only reports (an `observe` check that cannot withhold).
3. Any other check that can withhold the answer (an `observe` check that finds only nulls is one)
   is not skipped silently: without it the primary reading is `over_budget`. With
   `--allow-unchecked` the answer is returned and names the check that did not run.
4. The same in a later reading means that it does not run in full: it is sampled where §4.3 allows,
   and otherwise `not_run` (§4.4). The primary reading is left alone.

The output records each statement's estimate, prediction and actual time (`cost`), with or without
a budget, which is also what the fit learns from.

### 4.3 Find out cheaply whether the readings differ

To decide whether the user must choose, the runner needs to know whether the readings differ, not
their exact answers. A later reading that does not fit in full can run on a sample of the largest
table that both it and the primary reading scan, together with the primary reading on the same
sample. Its checks run on that sample too, and the verdict says so; a check that fails there may pass in
full, so that is provisional as well. The share `p` is the largest for
which both sampled readings and their checks are predicted to fit in half of what remains; without a
prediction it is 1%.

It applies only where:

- both readings end in a `group` whose aggregates are `count()`, `count(x)` or `sum`. A reading that
  lists rows would return other rows on a sample for reasons that have nothing to do with the
  ambiguity;
- neither tests for presence or absence in the sampled table: `has`, `lacks`, an `in`, a filter on
  a group's count, and also `count(distinct ...)`, an earlier `group` or `distinct` over it, `min` and `max`. Customers with an order and all
  customers are the same 100 when each has one, and 30 against 100 on a tenth of the orders. Customers with
  an order and customers with a paid order can both be 1,000 in full, and 300 against 100 on the sample;
- the sampled table is a table, not a view, and the engine can take the same sample twice
  (`TABLESAMPLE SYSTEM (p) REPEATABLE (seed)` in PostgreSQL). BigQuery documents no way to repeat
  a sample; there both readings must be in one fused query (§4.1), or it is not used;
- each reading's sample holds at least 100 rows that pass its filters. Nothing against nothing is
  not agreement.

Both verdicts are provisional and say so. `differ_sampled`: the agent asks which was meant, in
words ("all orders, or only paid ones?"), and the exact query runs for the one chosen. The sampled figures
are given as evidence, marked as from a `p`% sample, never as answers: a count of a tenth of the
rows is not the count. `agree_sampled`: the primary
reading's exact answer, with a note that the other reading agreed on a sample.

A fork's branches are answers, which a sample would change, so they are never sampled.

### 4.4 Report what did not run

A reading that fits neither in full nor on a sample is reported as not run, with its estimate:

```json
"readings": {
  "verdict": "incomplete",
  "primary": "per_customer",
  "columns": ["n"],
  "counts": [{"name": "per_customer", "rows": 1}, {"name": "per_order", "rows": null}],
  "not_run": [{"name": "per_order",
               "estimate": {"cost": 4.1e7, "rows": 3.2e8, "predicted_seconds_p90": 240},
               "why": "predicted 240 s at the 90th percentile; 11 s were left for it, half of the 22 s that remained"}]
}
```

The agent can then ask before spending: "This could also mean orders, which would take about
four minutes. Run it?"

**With three or four readings** each is compared with the primary, and the strongest finding is the
verdict: `differ`, then `differ_sampled`, `incomplete`, `agree_sampled`, `agree`. What did not run
is listed under every verdict, so a known difference is not hidden behind a missing reading. (Today
any reading that did not run makes it `incomplete`; the README changes with this.) The rows are chosen
and the status is `ok` only for `agree` and `agree_sampled`. The status is `differ` for `differ` and
`differ_sampled`, and `partial` for `incomplete`, as today; rows from a sample are marked as such in
`branches`. In these cases each reading's rows are in
`branches`, and the caller decides.

### 4.5 Remember the choice

When a user chooses a reading, the choice can be kept in the catalog, so that the next question
that uses the phrase has one reading and nothing extra runs. In a warehouse, where the same
questions recur, this is likely where most of the saving lies. The catalog has places for it, and
the models see them through `pipette describe` or in the review:

- a phrase that means a figure ("'revenue' means `payment.amount`"): an entry in `definitions`,
  with its query (`catalog_definitions.md`);
- a phrase that means a period or a habit of speech ("'last year' is the calendar year"): a line in
  `about`;
- a choice that stays open, because both readings are common: `choices`, which has the review say
  what the answer covers;
- how ties at a cut are handled: `defaults`.

The compiler applies the tie rule in `defaults` and uses `choices` to find what a program leaves unsaid;
the rest is text for the model, and nothing enforces it. What is missing is the
step from a chosen reading to an entry: a catalog operation of the MCP tool (S2) or a `pipette
define` command, with a person's consent, since it changes later answers for everyone.

### 4.6 Measuring it

A first measurement, 2026-12-17: the 1,567 reference queries of the coverage set on the 69 BIRD
training databases (PostgreSQL 17, one machine, no other load), each run twice with `EXPLAIN
ANALYZE`, timing the second run. The median execution time was under 2 ms and the longest 15 s.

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
cache: for one query in ten the cold first run took 15 times as long or more. A prediction
therefore needs a per-database fit and a margin for the cache, and the timeout stays the hard stop.
These databases are small and their statistics fresh; a warehouse, a loaded server and stale
statistics are where C5 must check whether this holds.

The databases used so far are too small to show any of this. The evaluation needs one large
fact table (a BIRD training database scaled to tens of millions of rows, or TPC-H at scale 10)
and ambiguous questions over it, and records per run: each statement's estimate and actual time,
how each reading was run (in full, fused, sampled, not at all), and the verdicts. Two questions to answer: how much fusion
saves against running readings alone, and how often a sampled verdict disagrees with the exact one.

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
| C1 | Shared work for readings (§4.1): fused aggregates, tested against the readings run alone. Needs the estimates of C2 to choose |
| C2 | The budget (§4.2, §4.4): `--budget` in seconds enforced by timeouts, `--budget-bytes`, `over_budget`, `not_run`, `cost` (estimate, prediction, actual) in the output; the learned prediction |
| C3 | Sampled verdicts for aggregate readings (§4.3) |
| C4 | Remembered choices (§4.5), with S2 |
| C5 | The large fixture and the cost measurements (§4.6) |
| S1 | Sessions in the library and a `pipette session` command; `save`, `refresh`, `drop`; the session catalog |
| S2 | The MCP tool (sessions are its natural shape) |
| T1 | Teacher data for both, then the next small-model training round |

F1 and F2 come first because they address losses we have measured. C1 and C2 come before any
use of readings on a warehouse, C2 first: it makes skipping explicit and gives C1 its estimates.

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
