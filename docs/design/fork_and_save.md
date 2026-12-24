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
recomputed per branch; a session (§4) can materialize it instead.

Output: `results` is a map from branch name to what a single program returns today (columns,
rows, observations), and `failures` names the branch a failed check belongs to. A failed check
in one branch withholds that branch's rows only.

### Limits in the first version

- At most 4 branches; no fork inside a branch, a `let`, or a sub-pipeline.
- The library and CLI return all branches; the evaluation harness scores the branch the question
  asks for, by name (§5).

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
  write both; training teaches it when (§5). A checker rule that proposes readings (for example,
  a count after a to-many join: count the entity or the joined rows) is a later step.
- `agree` holds for this data only. It is reported as an observation, not as proof that the
  readings are equivalent.

## 4. `save`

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

## 5. Evaluation and training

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

## 6. Phasing

| Step | Work |
|---|---|
| F1 | `fork` and `readings` in the parser, checker and runner; JSON output with `results`, `agree`/`differ` and the difference |
| F2 | The ambiguity set and harness support (score by branch, flag metrics) |
| S1 | Sessions in the library and a `pipette session` command; `save`, `refresh`, `drop`; the session catalog |
| S2 | The MCP tool (sessions are its natural shape) |
| T1 | Teacher data for both, then the next small-model training round |

F1 and F2 come first because they address losses we have measured.

## 7. Open questions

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
