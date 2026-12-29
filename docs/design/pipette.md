# Pipette: A Query Language Designed for AI Agents

**Status:** DRAFT 0.4 — proposal (2026-12-11). §14 (added 2026-12-12) records what has since been
built and measured, and where the code differs from §0–§13, which are unchanged. Written from a design
conversation, revised against the survey in `pipette_survey.md` (0.3), then revised after an
independent design review (0.4). §13 records the decisions so far, both sets of proposed
revisions, and what is still undecided.
"Pipette" is the name chosen on 2026-12-11 (tagline: *the Smart Query Language*); drafts 0.1–0.3
called it "machineSQL". Only a quick web search for collisions was done, not a trademark check.
**Scope:** the language (semantics, core operators, intent-operator catalog, surface syntax), the
agent-facing feedback channel, translation backends, how it plugs into a database engine, and how we decide
whether it is worth building.
**Note on Zeta.** Pipette was designed alongside Zeta, a database engine written in Rust by the
same author ([zeta-lite](https://github.com/genezhang/zeta-lite) is its public in-browser build).
Zeta is Pipette's first planned native target, and drafts of this document referred to its
internal design documents and source. Those references are rewritten here as what any engine
needs to provide; Pipette itself depends on no engine and emits PostgreSQL SQL.
- `docs/sql_pgq.md` — graph pattern queries; relevant to the hierarchy operators (§6.3).
- `docs/design/pipette_survey.md` — survey of existing query languages and the LLM evidence;
  its §1 lists what changed this draft.

---

## 0. Summary

Pipette is a **typed relational algebra with a text form**, written by models and read by
machines. Humans neither write nor read it; they read *translations* of it (natural language,
SQL, relational algebra).

- **A small closed core:** 16 core forms (3 sources and bindings, 13 relation-to-relation
  operators) plus a write class (§5). Any piece of a query can be named, inspected and reused.
- **An operator catalog on top:** intent-level operators (`latest_per`, `sessionize`,
  `has_all`, …) and domain definitions (`active_customer`, `net_revenue`) are *macros over the
  core*, defined in a catalog by one mechanism. Core is fixed; the standard library and
  per-database definitions are catalog entries (§6).
- **Operators can run on purpose-built algorithms.** Because the program is machine-written, a
  larger operator vocabulary costs no human learning time, so each recurring pattern can carry a
  native physical implementation, with its SQL expansion as the reference semantics and the test
  oracle (§6.6).
- **Silent defaults become required arguments, and a choice that mattered is reported.**
  `LIMIT` without an order, window frames and outer-join preservation are stated in the program,
  and so is what a tie does, where rows really tie.
  Nulls, ties and fan-out are also *observed* at run time: the result says when one of them
  changed the answer on this data (§5.4, §8.1).
- **A feedback channel designed for an agent loop:** structured diagnostics with candidate
  fixes, value grounding, stage-by-stage inspection, token-budgeted results, and two-phase
  writes (§7, §8).
- **Syntax is the least important part**, so it is a swappable *skin* over one canonical
  grammar and chosen empirically (§7).
- **Runs on today's engine first:** phase 0 compiles to PostgreSQL-dialect SQL (§4.2, §12).

The bet is that most text-to-SQL failures are not syntax errors. They are silent semantic errors,
schema and value mis-grounding, errors an agent cannot act on, and unbounded effects. §11 is the
experiment that tests the bet before we commit to building the engine side.

The survey supports the center of the bet: most wrong queries run without error, and
written-down semantics were worth about a model-tier jump. It weakens three assumptions in the
first draft: that pipe syntax is easier for models (the one controlled test is negative), that
constrained decoding is the strongest lever (little headroom on frontier models), and that
Greek symbols would save tokens (they cost more on every tokenizer measured). §13 lists the
revisions.

The 0.4 review found that the three headline rules (nulls N1, ties T1, fan-out F-1) are checks
over a bound plan, so they could run as a strict linter on plain SQL, and that the 0.3 experiment
could not tell "new language" from "strict rules". It also demonstrated holes in N1 and F-1 on
PostgreSQL. This draft therefore (a) adds strict-SQL arms and makes beating them the gate (§11,
§12), (b) rewrites N1 and F-1 (§5.4, §5.6), and (c) cuts the first build to a subset of the core
(§12). What the language can add beyond a linter is narrower than 0.3 claimed: relationship
navigation and per-row aggregates that make the outer-join and fan-out bugs unwritable instead of
detected, required arguments at write time, one algebra under the operator catalog, and
previewable writes. Whether that residue is worth a language is what Ph0 and Ph1 decide.

---

## 1. Why SQL is hard for a model

The failure classes below are what the language is designed against. Each later section says which
it answers.

| # | Failure class | Examples |
|---|---|---|
| F1 | **Clause order and scoping rules** | `SELECT` list written before the model has named the table; aliases visible in `ORDER BY` but not `WHERE`; `HAVING` vs `WHERE` vs `QUALIFY` placement. *No study shows FROM-first syntax improves accuracy, and the one controlled test is negative (survey S1).* |
| F2 | **Silent wrong answers** — the query runs and returns plausible data | join fan-out then `SUM`; `COUNT(*)` after `LEFT JOIN` returns 1 for "no match"; filter in `ON` vs `WHERE` on an outer join; `NOT IN` with a `NULL`; three-valued logic; `ROW_NUMBER` vs `RANK` on ties; `LIMIT` without `ORDER BY`; empty-set division |
| F3 | **Grounding** | invented tables/columns; `'active'` vs `'ACTIVE'`; not knowing what "active customer" or "revenue" means *in this database* |
| F4 | **Errors written for humans** | prose messages; the agent guesses the fix |
| F5 | **Open-ended effects** | `DELETE` looks like `SELECT` until it has run |
| F6 | **Long idioms** | latest-per-group, top-n-per-group, sessionization, relational division, cohort retention: 5–15 lines each, each with a classic bug |

F2 is the one that matters most. A hallucinated column fails loudly; a fan-out sum ships.
Calibrate expectations, though: in BIRD-FanOut, grain-aware hints cut fan-out errors from 18.4%
to about 13% of runs, yet overall accuracy moved less, "because most remaining errors are not
fan-out". Each silent class will move the headline only a little, so the language has to cover
all of them (survey §5).

**Design thesis.** Make F2-class mistakes *unrepresentable or loud*; make F3 impossible to
generate and cheap to repair; give the agent a feedback channel (F4) and a write protocol (F5)
instead of prose errors and open effects. Surface syntax (F1) is not where the accuracy is, and
the evidence does not show that changing it helps (survey S1). We keep pipelines because every
prefix is a valid, inspectable query (§8.3), not because they are easier to write.

**What a linter cannot do.** A strict mode on SQL can detect an unhandled null or a fan-out sum.
It cannot make `count(orders)` mean "per customer, 0 if none" or give "customers with no orders"
a one-token spelling, and it has no place to hang catalog operators or effect plans. Those are the
language's own claims; the rest of this design also benefits SQL and should ship there if the
language does not earn its place (§12).

---

## 2. Goals and non-goals

Ordered. A lower goal never trades against a higher one without measurement.

| # | Goal | Measured by (§11) |
|---|---|---|
| G1 | **Correct on the first try** | M1 execution accuracy; M2 silent-wrong rate (runs, differs from gold) |
| G2 | **Cheap to repair** | M3 accuracy after ≤3 turns; turns to fix |
| G3 | **Few tokens to a correct answer** | M4 total tokens (input + reasoning + output + repair turns), *not* final-query length |
| G4 | **At least as expressive as practical SQL** | feature-checklist coverage; M5 share of tasks needing the escape hatch |
| G5 | **Composable** | M1 sliced by query-complexity bucket; any relation-valued subexpression nameable and reusable |
| G6 | **Unambiguous to lex and parse; no identifier is ever unwritable; constrained-decoding friendly** | M6 invalid-program rate |
| G7 | **Verifiable by translation** | M7 back-translation fidelity; one canonical text per program |
| G8 | **Fast to execute:** an operator may run on a purpose-built algorithm | M8 engine cost of the native implementation vs. the operator's own SQL expansion on the same engine and data |

Any token-saving feature must show no loss on M1/M2 (G3 never overrides G1). A native
implementation never changes results (G1); it is kept only if it measurably beats its expansion (M8).

**Non-goals.**

- N1. Human writability or readability of the language itself.
- N2. Resembling SQL. Familiar *vocabulary* helps (§13, R1); SQL *structure* is not a goal.
- N3. Replacing SQL for applications, BI tools and people. SQL stays the interface for all of them.
- N4. A new storage or execution engine. Pipette lowers to the existing pipeline.

---

## 3. Principles

- **P1. Wrong is unrepresentable or loud.** Prefer turning a known pitfall into a type error over
  documenting it.
- **P2. Closed algebra.** Every operator is relation → relation. Scalar, row and relation are
  distinct types.
- **P3. Every stage has a known schema.** Any pipeline prefix can be run and inspected.
- **P4. Say the intent, not the mechanism.** "Customers with no orders", not
  `LEFT JOIN … WHERE o.id IS NULL`.
- **P5. A silent default that changes the answer becomes a required argument** (window
  frame, ordering of a limit). Where the data can show cheaply that it changes nothing, it is
  required only when it does (ties, T1). A required argument does not give the model
  information the question lacked, so it is paired with P12.
- **P6. Position, not reservation.** Structural words are recognized by position, and any
  identifier that collides with one is written quoted (§7.1). No name is unusable.
- **P7. One definition mechanism.** The standard library and each database's domain definitions
  are catalog entries expanded to core. Nothing else extends the language.
- **P8. Verifiable by translation.** Every program translates to SQL, to natural language, and to
  relational algebra, and has one canonical text.
- **P9. Never less powerful than SQL.** Recursion is core; an escape hatch exists, is typed, and
  is counted (M5).
- **P10. An operator is semantics plus an optional physical algorithm.** Its expansion is the
  reference semantics; a native implementation must be observationally equivalent to it (§6.6).
- **P11. A familiar name keeps its familiar semantics.** Where a stage shares a name with SQL
  (`join`, `filter`, `group`, `window`, `take`), it means what SQL means unless there is a stated
  reason and a diagnostic. Where the meaning differs, use a different word. Frontier models rarely
  fail on unfamiliar syntax now; they fail on constructs that look like SQL and are not
  (survey S3, KQL's `innerunique` join as the counter-example).
- **P12. Loud when it happened.** A policy the program chose (a tie-break, a null default, an
  `if_empty`) is echoed in the result with what it did on this data: "rows 5 and 6 tied on
  revenue", "37 of 1,204 rows had a null discount and were dropped". The check for a silent
  error is made against the data, where it is exact, and the agent or its host can decide to ask
  the person. Where P5 and P11 pull apart (SQL's default is itself the trap), P5 wins: a required
  argument is not a changed meaning.

---

## 4. Where it sits in an engine

### 4.1 Architecture

An engine that already separates per-dialect parsing front-ends from a binder and a
dialect-neutral logical plan (Zeta does) can take Pipette as **one more front-end**, with its own
*semantics* rather than a dialect's.

```
  PG text     MySQL text     Spark SQL text        Pipette text (a skin)
     │            │               │                        │
     │            │               │               ┌────────▼─────────┐
     │            │               │               │ parse + expand    │  catalog ops → core
     │            │               │               │ typed core AST    │
     │            │               │               └────────┬─────────┘
     │            │               │                        │ lower (§4.2)
     └────────────┴───────┬───────┴────────────────────────┘
                          ▼
                   BINDER → logical plan → optimizer → executor
```

### 4.2 Lowering phases

| Phase | Lowering | Why |
|---|---|---|
| **L0** | Pipette → **PG-dialect SQL text**, executed by any PostgreSQL-compatible engine | Works today, engine-independent, enough to run the §11 experiment. Also the translation backend (§9). |
| **L1** | Pipette → the engine's parser AST (skip text) | Removes a print/re-parse; keeps source spans for diagnostics |
| **L2** | Intent operators and `expect` carried as **logical nodes** into the planner | Engine can use purpose-built algorithms (skip-scan for latest-per, single-pass sessionize) instead of rediscovering intent from `ROW_NUMBER() … = 1`. A goal (G8), designed in §6.6 |

### 4.3 What a native target needs

Checked against the first planned target (2026-12-11); stated here as requirements.

- **Logical plan nodes** for scan, project, filter, sort, limit with ties (`WITH TIES`), offset,
  distinct (with `DISTINCT ON`), aggregate and grouping sets, join, set operations, window,
  recursive CTE, and a materialize or shared-subplan node. The core operators map onto these
  (table in §5.3); the algebra is not a stretch for a mature planner.
- **Semi- and anti-joins.** Engines often have them as join types but produce them only from
  internal rewrites. Until a front-end can emit them, `has(…)` / `lacks(…)` lower to
  `EXISTS` / `NOT EXISTS`.
- **Foreign keys in the catalog**, the raw material for named relationships (§5.5).
- **Correlated subqueries and `LATERAL`.** `apply` and per-row nests (§5.3, §5.6) lower through
  them, so their lowering depends on how complete the engine's support is.
- **Branches and snapshot-isolated transactions**, which §5.7 uses for previewable writes.
- **Transport (decision D3, §13): an MCP tool.** A thin server over the SQL surface, with
  capability tiers that map to SQL grants and a read-only-by-default `query` tool; Pipette adds a
  sibling tool (or a `language` argument on `query`) that returns result, diagnostic and
  effect-plan JSON. Until it exists the eval harness (§11) calls the compiler in-process. No wire
  protocol change is needed, because L0 emits SQL text.

---

## 5. The core language

The notation in this doc is the **keyword skin** (§7), chosen for readability in a design doc.
`|` chains stages; each stage is relation → relation.

### 5.1 Values and types

- Three kinds of value: **scalar**, **row**, **relation**. A subquery's kind is part of its type,
  so a relation can't be used where a scalar is required.
- **Bag semantics** (as SQL): duplicates are preserved; `distinct` is explicit.
- Every scalar type carries **nullability**: `T` if the catalog says `NOT NULL`, else `T?`.
- Types and functions come from one canonical table (the binder's), not from any dialect.

### 5.2 Programs and bindings

A program is a pipeline, optionally preceded by named bindings.

```
let recent = orders | filter placed_at in last(90d)
recent | group customer_id : n = count()
```

Bindings form a DAG (no forward references, no recursion outside `fixpoint`). Any pipeline can
appear wherever a relation is expected: a join target, an `apply` body, inside `has(…)`, a set
operand. Models write queries bottom-up; each binding can be run and checked on its own.

`now` is fixed once per program, so `last(90d)` is stable within a run.

**Parameters.** A program may declare typed parameters (`$since: timestamp`) that the caller binds
in the tool call. Values are never spliced into the text, so a parameterized program keeps one
canonical form and reuses the engine's parameterized plan cache.

### 5.3 Core forms (16)

| # | Operator | Meaning | `LogicalPlan` | SQL idiom |
|---|---|---|---|---|
| 1 | `from` | source: table, view, binding, table function | `Scan` / `FunctionScan` | `FROM` |
| 2 | `values` | literal relation (tests, parameters) | to verify | `VALUES` |
| 3 | `let` | name a pipeline | CTE; `Materialize`/`CachedScan` when shared | `WITH` |
| 4 | `filter` | keep rows where the predicate is true (unknown drops) | `Filter` | `WHERE` **and** `HAVING` **and** `QUALIFY` — one operator, meaning by position |
| 5 | `derive` | add computed columns | `Project` | select-list expressions |
| 6 | `keep` | project / rename columns (`keep a, b as c`) or drop them (`keep except x`) | `Project` | select list |
| 7 | `group` | group keys + aggregates (`rollup`/`cube`/`sets` forms) | `Aggregate` / `GroupingSetsAggregate` | `GROUP BY` |
| 8 | `join` | pair rows from two relations; `how` ∈ `pair`, `keep_left`, `keep_right`, `keep_both`; condition by `via` (relationship) or `on` (expression) | `Join` (Inner/Left/Right/Full) | `JOIN` |
| 9 | `apply` | run a dependent pipeline per row (`lateral`); `keep_left` keeps rows with empty result | correlated subquery / `LATERAL` (§4.3) | `LATERAL`, `CROSS/OUTER APPLY` |
| 10 | `sort` | order rows; null placement explicit (§5.4) | `Sort` | `ORDER BY` |
| 11 | `take` | limit; ordering and tie policy explicit (§5.4) | `Limit` / `Offset` (`ties_keys`) | `LIMIT`/`OFFSET`/`FETCH … WITH TIES` |
| 12 | `distinct` | deduplicate whole rows; `distinct on keys` needs an order, like `take` (§5.4) | `Distinct` | `DISTINCT`, `DISTINCT ON` |
| 13 | `window` | compute window columns over partition/order/frame; the frame is required for frame-sensitive functions | `Window` | `OVER (…)` |
| 14 | `combine` | `union` / `intersect` / `except`, `all` or distinct; columns matched **by name** | `SetOp` | set operators |
| 15 | `fixpoint` | least fixed point of a monotone recursive pipeline (set semantics) | `RecursiveCte` | `WITH RECURSIVE` |
| 16 | `expect` | assert a property of the relation at this stage; fails the program if false | **new** (plan node or runtime check) | no equivalent |

Notes:

- **`has(…)` and `lacks(…)` are predicates, not join modes.** They are expressions of type
  boolean over a relationship path or a sub-pipeline: `filter has(orders)`,
  `filter lacks(orders | filter placed_at in last(90d))`. As predicates they combine freely with
  `and` / `or` / `not`, which `LEFT JOIN … IS NULL` cannot. They lower to `EXISTS`/`NOT EXISTS`
  (§4.3).
- **`filter` position replaces three SQL clauses**, which removes F1's `WHERE`/`HAVING`/`QUALIFY`
  placement rules.
- **`lacks` is `NOT EXISTS`**: a null key never matches, so such a row is kept. It is not
  `NOT IN`, which returns nothing when the subquery contains a null; DuckDB's `ANTI JOIN` already
  differs from `NOT IN` the same way (survey §4). `x not in (pipeline)` over a nullable column
  needs an N1 policy.
- **`from`, `values` and `let` are sources and bindings**, not relation-to-relation operators;
  the other 13 are.
- **`window` has no default frame.** SQL's default (`RANGE … CURRENT ROW`) includes peers, so a
  running sum over tied order keys repeats (two orders of 70 and 30 on the same date both show
  100 on PostgreSQL 17) and `last_value` returns a peer. An aggregate or `first`/`last`/`nth`
  value with an order must state `frame: rows | range | groups …`. Ranking functions need none.
- **`combine` matches columns by name**, and both sides must have the same names and compatible
  types. SQL matches by position, so `name, region` union `region, name` runs and returns
  `east | Bob`. `combine … by position` exists and must be written.
- **`distinct on keys` follows the `take` rule**: it keeps the first row per key of an
  established order, so it must directly follow a `sort` whose keys, with the `distinct` keys,
  determine one row; otherwise write `distinct on keys any`.
- **`fixpoint` is restricted so "least fixed point" is defined.**
  - The recursive reference may not appear under `group` or an aggregate, a window, `lacks`, the
    right side of `except`, `take` or `distinct on` (the body must be monotone).
  - The default is set semantics (`union`, distinct), which terminates on any body that creates
    no new values. `fixpoint all` keeps duplicates and needs a stated bound.
  - It raises when its iteration or depth cap is reached instead of truncating (Logica's depth-k
    unrolling returns incomplete answers silently), and requires a stated cycle policy.
  - Recursion with aggregation (shortest path, bill-of-materials roll-up) is written as a
    `fixpoint` followed by `group`, or through `reach`/`path` (§6.3). PostgreSQL rejects an
    aggregate in the recursive term, so no other form lowers at L0.
- **Writes** (`insert`, `change`, `delete`, `merge`) are a terminal class, not part of the 16
  (§5.7).

### 5.4 Expressions, nulls, ordering

- Expressions are the scalar sub-language: arithmetic, comparison, boolean logic, `case when …
  then … else …`, functions from the canonical table, `has`/`lacks`, aggregates over relationship
  paths (§5.6), `in last(…)` style range tests, and `scalar(pipeline)`. `scalar` takes a
  one-column relation: more than one row is an error and zero rows is null, so "orders above the
  overall average" is `filter total > scalar(orders | group : a = avg(total))`.
- String literals are single-quoted and a quoted identifier is double-quoted, as in SQL (P11).
- **Three-valued logic is the semantics**, as in SQL, so lowering is faithful. Draft 0.3 claimed
  that a program passing N1 evaluates the same under two- and three-valued logic. That is
  withdrawn: its `known(x)` form had no defined meaning under `not` (on a four-row fixture,
  `not (discount > 15)` returns 1 row under SQL's logic and 3 under the two-valued reading).
  `known(x)` is removed; write `x is not null and …`.
- **Nullability is part of every type.** A column is `T` if the catalog says `NOT NULL`, else
  `T?`. `keep_left` makes the right side's columns `T?` (`keep_both` makes both sides'). Each
  function in the canonical table declares its result nullability (`lag`, `nullif`, JSON access
  give `T?`). An aggregate other than `count` over a possibly empty input is `T?`. Inside the
  scope of an `x is not null` conjunct, `x` is `T`.
- **Null rule N1 (rewritten in 0.4): report what nulls did, and fail when they did something the
  program did not acknowledge.**
  - A *null-sensitive site* is a `T?` operand in a comparison, arithmetic, a join condition, a
    sort key, a **group key**, an **aggregate argument** or an `in` test.
  - A program may state a policy at the site: `x ?? d` (default), `x is null` / `x is not null`,
    `x same y` (null-safe equality, `IS NOT DISTINCT FROM`), `sort … nulls: first | last`,
    `avg(x) nulls: skip`, `group k nulls: group | drop`.
  - For a site with no policy, the run counts the rows whose operand was null (k of n).
    - k = 0: nothing is reported. Most queries stay terse.
    - k > 0, agent mode: the program fails with `null_effect`, which names the site, k and n,
      what SQL's semantics would do with those rows ("dropped by the filter", "skipped by
      `avg`", "formed their own group", "sorted first"), and the policies that would accept or
      change it. The agent chooses with the count in hand.
  - A stated policy is echoed in the result's `observations` (§8.1) with its k, so a `?? 0` that
    changed 37 rows is visible to the agent and to whoever reads the back-translation.
  - A session for human or exploratory use may relax the failure to a warning.
  - **Why this replaces the 0.3 rule** (a static error on every unhandled nullable operand):
    - Its cheapest repair is itself a silent error. With `discount` values {null, 20, 10, null},
      `avg(discount)` is 15 and `avg(discount ?? 0)` is 7.5, and `filter (discount ?? 0) < 15`
      returns 3 rows where SQL returns 1 (PostgreSQL 17). An error that `?? 0` silences trains
      that reflex.
    - It did not cover aggregate arguments or group keys, where nulls also change answers.
    - Schemas outside teaching examples declare few columns `NOT NULL`, so it would fire on most
      predicates whether or not a null exists (unverified; measured in Ph0 as M9).
  - **Cost.** Counting needs a probe per site. At L0 it is an extra aggregate over the stage's
    input. When `explain` puts the probe over the caller's budget, N1 falls back to the static
    rule: an unhandled site is an error before running. How often that happens is OQ1.
- **`take` rule (T1).** `take n` without a preceding `sort` is an error; write `take any n` to
  ask for an arbitrary n. With a sort, a tie policy can be stated:
  `take 5 by revenue desc ties: keep | break(<cols>) | error`. With none, the answer is withheld
  when rows n and n+1 tie and any column but the sort keys is read or returned afterwards
  (`default_settings.md`, §3); where no check can run, the policy is required. `keep` is `WITH TIES`;
  `break` is a tie-break and is accepted only when the sort keys plus `<cols>` contain a key of
  the relation (§5.6), since otherwise it is not deterministic; `error` fails if rows n and n+1
  tie. Under `keep` and `break`, the result's `observations` say whether a tie occurred at the
  cut (P12), because "top 5 regions" does not say what to do with one and the model cannot know.
- **Order does not flow through operators.** A `sort` must be the last stage or be directly
  followed by a stage that consumes order (`take`, `distinct on`). A `sort` followed by anything
  else gets an `order_discarded` diagnostic. Ordered aggregates and windows state their own
  order. Draft 0.3 tracked order as a property that `join` preserves; SQL does not guarantee
  that, and a subquery ordered by `total desc` came back in join-key order under a merge join on
  PostgreSQL 17. One order is kept, by stating it again at the end of the query: that of the
  program's last `take`, where only `keep`, `derive`, `filter` or `join` follow, since "the top 15
  by balance" is a list in that order.
- **Aggregates.** `count(distinct x)`; a per-aggregate condition `sum(total) where status =
  'shipped'` (SQL's `FILTER`); ordered-set and ordered aggregates state their order
  (`percentile(total, 0.5)`, `array_agg(sku order: sku)`). Over an empty set they follow SQL
  (`sum` → null, `count` → 0), the result type is `T?`, and N1 reports when that null reached a
  site.

### 5.5 Joins

SQL's `JOIN` mixes three independent questions. Pipette separates them:

1. **Which rows pair?** A named relationship (`via`), or an explicit expression (`on`) for
   non-equi, range or as-of conditions.
2. **What happens to unmatched rows?** `how: pair | keep_left | keep_right | keep_both`.
3. **What happens to multiplicity?** Either pair (rows multiply) or aggregate over the matches
   (a nest, §5.6).

**Relationships are named edges, not natural joins.** The catalog supplies a *default condition*
for a named relationship derived from foreign keys: `orders.customer` (to-one) and its inverse
`customer.orders` (to-many). A table with two FKs to the same table has two differently named
relationships (`shipping_address`, `billing_address`). A relationship is never inferred from
equal column names. `join customer` follows the relationship named `customer`; `join customer on
<expr>` states the condition itself. Where the schema declares no FK, or the path is not
an FK (polymorphic or soft references), relationships are **declared explicitly** in the catalog
(decision D2, §13), for example (syntax illustrative):

```
relationship customer.orders -> orders.customer
  on orders.cust_ref = customer.id
  cardinality one_to_many
```

An agent may also **propose** a relationship from data inspection. A proposal carries its
evidence (the share of child values found in the parent key, parent-key uniqueness, null rate),
is stored as `proposed`, and is **not part of the generated grammar until a person approves it**.

**`on` joins state their cardinality.** A join by `on <expr>` (no named relationship) declares or
infers its cardinality (`one_to_one`, `many_to_one`, `one_to_many`, `many_to_many`; inferred when a
key is provably unique), for example `join customer on orders.cust_ref = customer.id expect
many_to_one`. A mismatch at run time is an error, and `unmatched: error` asserts that no row is
dropped. This is dplyr's `relationship =` / `unmatched = "error"` and Polars' `validate`, made
mandatory because both default to no check.

**Aliases.** Any relation operand can be named with `as` (`from employee as e | join employee as
m on e.manager_id = m.id expect many_to_one`), which is how a self-join, or one table reached
twice, is written. Columns are then qualified by the alias.

**A filter on the right side of an outer join is a stage on the right operand**, not a clause:

```
orders | join keep_left (shipments | filter status = 'delivered') via shipment
```

so "filter in `ON` vs `WHERE`" (F2) cannot be confused: one means filtering the right operand
before the join, the other is a `filter` stage after it, and they read differently.

| Intent | Pipette | SQL today |
|---|---|---|
| orders with their customer | `orders \| join customer` | `JOIN` |
| all orders, shipment if any | `orders \| join keep_left shipment` | `LEFT JOIN` |
| customers that have orders | `customer \| filter has(orders)` | `EXISTS` / `IN` |
| customers with no orders | `customer \| filter lacks(orders)` | `NOT EXISTS` / `LEFT JOIN … IS NULL` |
| per customer, order count (0 if none) | `customer \| derive n = count(orders)` | `LEFT JOIN` + `GROUP BY` + `COALESCE`, or a correlated subquery |
| top 3 orders per customer | `customer \| apply (orders \| sort … \| take 3 …)` | `LATERAL` / window + filter |
| price as of the order time | `as_of` (§6.3) | no portable form |

### 5.6 Aggregation over related rows, and fan-out safety

An aggregate over a relationship path is evaluated **per row of the current relation**:
`count(orders)` on `customer` is "the number of orders of *this* customer", 0 if none. It is
specified as the correlated form; the optimizer decorrelates. This removes the `COUNT(*)`-after-
`LEFT JOIN` bug by construction.

A relationship path resolves against the row's **entity**: it is usable while the stage's schema
still carries that entity's key. After a `group`, or a `keep` that drops the key, `has(orders)`
or `count(orders)` gets a `no_entity` diagnostic that names the stage to move it before.

**Fan-out check (rule F-1, rewritten in 0.4 on grain).** Draft 0.3 flagged only "a column of R
aggregated after a to-many join". That missed the most common cases and rejected correct ones
(all run on PostgreSQL 17, customer → orders → items, Ann has 2 orders and 3 items):

| Program | Result | 0.3 rule |
|---|---|---|
| "orders per customer" as `count()` after both joins | Ann 3 (true 2) | missed: no column of `orders` is aggregated |
| `sum(orders.total)` as a window aggregate after both joins | Ann 250 (true 150) | missed: not a `group` |
| `max(orders.total)` after both joins | correct | rejected |

The rule is now stated on **grain**, the set of columns that identifies a row at each stage:

- **Key inference.** Each stage's keys are derived from the catalog's primary and unique keys:
  - `filter`, `derive`, `sort`, `take` keep them;
  - a to-one `join` keeps the left side's keys, and a to-many `join` gives left key plus right
    key;
  - `group` gives the group keys; `distinct` gives all columns;
  - `keep` keeps a key only if all its columns survive;
  - `combine all` and unverified relationships give *unknown*.
- **Every duplicate-sensitive aggregate names what it ranges over.** `sum(orders.total)` ranges
  over orders. A bare `count()` is allowed only when the relation's grain is one entity (no
  to-many join upstream); otherwise it must say `count(orders)` or `count(items)`. This is P5
  applied to "count of what".
- **The check.** If the stage's grain is finer than the entity the aggregate ranges over (its
  rows were multiplied by a to-many join), the program gets a `fanout` diagnostic with fixes
  ("aggregate before joining", "use a nest", "`count(distinct orders.id)`"). It applies to
  `group` aggregates and window aggregates alike.
- **Exempt:** aggregates that duplicates cannot change (`min`, `max`, `count(distinct …)`,
  `bool_and`, `bool_or`), and a `group` whose keys, with the entity's own primary key, contain a
  key of the rows: each row of the entity is then in a group at most once (a balance added up
  for each Sunday it was open on). This holds only where the joins that repeated the rows said
  `expect many_to_many`: `orders | join items | group items.sku : sum(orders.total)` also has an
  order once per group, but credits its whole total to every item, and stays refused.
- **A `group` does not undo a repeat.** An entity whose rows were repeated is single again only
  if one of its rows settles all the group keys: they are its own columns, those of a row it
  meets one of (an order's customer), equal to such a column by a join, or computed from them.
  Until then, or until a `group` holds each of its rows once again (duplicates taken out, then
  a total per category), a value carried from it is not added up; the groups' own values are, also as a
  share of a window's total or multiplied by a carried one.
- **Unknown grain** is not guessed: the diagnostic asks for an `expect unique(…)` at that stage,
  which then supplies the key.

Key inference through every operator is the real cost of this rule and is what OQ3 has to size.

Cardinality is **derived from constraints** (PK, unique, FK) and verified against the data when a
relationship is declared by hand. LookML, Cube and Malloy trust a declared `relationship` and
primary key, so a wrong declaration gives silent wrong answers (survey S8). A relationship with no
constraint behind it is marked `unverified`, and the fan-out check treats it as to-many. In agent
mode the check **rejects with a named fix** (the MetricFlow and Malloy `join_many` approach). The
alternative, auto-correcting with symmetric aggregates (Looker, Cube), makes sums right without
telling the agent the grain; revisit it only if rejection costs too many questions (MetricFlow lost
3 of 11 benchmark questions to its static hop limit).

### 5.7 Effects and writes

- A pipeline ending in a write (`| delete`, `| change set status = 'inactive'`,
  `incoming | insert into users`, `incoming | merge into users on id`) is a **proposal**. It does
  not run. It returns an **effect plan**:

  ```json
  {"kind": "effect_plan", "op": "delete", "table": "users",
   "rows": {"count": 12403, "exact": true},
   "cascades": [{"table": "sessions", "action": "delete", "rows": 88120}],
   "sample": [ ... 3 rows ... ],
   "commit_token": "…", "expires": "…"}
  ```

  `commit '<token>'` applies it.
- **Several writes in one transaction.** A `transaction { … }` block holds several write
  pipelines and returns one effect plan and one token; it commits atomically. A write stage
  yields the rows it affected (SQL's `RETURNING`), so a later statement in the block can use
  them: insert an order, then its items with the new order id.
- **The token is a binding, not a password.** It is bound to the principal, the program text, the
  catalog version (§6.2), the snapshot the preview ran at, and an expiry. Commit re-runs at a
  fresh snapshot and fails with `effect_changed` if the affected key set differs from the
  previewed one (proposed answer to OQ7).
- **Who may commit.** If the agent that proposed can also commit, two phases protect nothing. A
  policy sets thresholds (rows, tables, cascades) below which the proposer may commit and above
  which a second principal, a person or a policy service, must.
- The preview is cheap on an engine with snapshot isolation: execute in a transaction and roll back, with
  exact counts when affordable and marked estimates otherwise.
- **Branch mode:** `on branch <name> | …` applies writes to a branch immediately; a person or a
  test diffs and merges, on an engine with branches (§4.3).
- **Capabilities scope the grammar, and the engine still enforces.** A read-only credential gets
  a grammar with no write operators, which keeps the model from proposing writes. It is not the
  authorization check: the engine role is. The escape hatch (`sql'…'`) and volatile functions
  bypass the grammar, so they are unavailable to a read-only profile unless the engine role is
  itself read-only.
- **Not covered:** explicit row locking (`FOR UPDATE`) and interactive multi-round transactions.
  An agent that needs them uses SQL.

---

## 6. Intent operators and the operator catalog

### 6.1 One mechanism, three populations

| Tier | Size | Lives in |
|---|---|---|
| **Core** (§5.3) | 16 forms + writes, fixed | the engine |
| **Standard library** | ~35 (estimated from recurring SQL patterns; pared by the admission rule in Ph3) | a catalog that ships with the system |
| **Domain** (`active_customer`, `net_revenue`, `fiscal_quarter`) | unbounded | each database's catalog |

The standard library is the same kind of object as a domain catalog, not special-cased. Only the
core cannot be defined in terms of anything else.

Three kinds of definition: **`op`** (relation → relation), **`pred`** (row → boolean), **`measure`**
(group of rows → scalar).

### 6.2 Definition format

```
op latest_per(r: relation, key: cols, by: col, ties: error | keep | break(cols),
              nulls: last | first | drop)        -- required when `by` is nullable
  requires  r has key, by
  returns   r.schema
  says      "the most recent row of {r} for each {key}, ordered by {by}"
  ensures   unique(key) unless ties = keep
  expands   r
            | window rk = rank() over (partition key order by desc nulls: nulls)
            | filter rk = 1
            | keep except rk
            | expect unique(key)            -- only when ties = error
  native    argmax_by_group               -- optional registered physical operator (§6.6)
  tests     fixture → expected result
```

```
pred active_customer on customer
  says      "placed an order in the last 90 days"
  expands   has(orders | filter placed_at in last(90d))
```

- **`ties` has no default here** (P5; `take` asks only when rows tie, T1). `ROW_NUMBER` vs `RANK` is F2 in one word. The expansion uses
  `RANK` so ties are *visible*, then `expect` turns the unwanted case into a loud failure.
  `first` is deliberately not an option: it is nondeterministic. `break(cols)` expands to
  `row_number()` ordered by `by` then `cols`, and is accepted only when `key`, `by` and `cols`
  together contain a key of `r`; otherwise it would be `first` under another name.
- **`nulls` has no default either.** PostgreSQL sorts nulls first under `desc`, so without it the
  "latest" order of a customer is the one with no timestamp (run on PostgreSQL 17).
- **`says`** is the operator's natural-language form. Back-translation (§9) renders
  "active customers" instead of twelve expanded lines, which makes the human or second-model
  check far better.
- **`ensures`** states a guarantee the engine can check at run time; it is an agent
  self-verification hook.
- **Hygiene.** Expansion cannot capture the caller's column names; a definition's free names are
  its parameters and catalog objects. Operators may use other operators, acyclically; recursion
  only through `fixpoint`.
- **Invoker's rights, and what that exposes.** A definition runs with the *caller's* privileges,
  so it can never read more than the caller can. The risk runs the other way: a low-privilege
  author's operator runs with a high-privilege caller's access. So only reviewed definitions
  enter a catalog (authoring is a privilege), a definition cannot contain a write except through
  an effect plan, and effect plans and audit views show the *expanded* core. Row-level
  security is not available on every target engine, so nothing here may rely on it. Definer's rights are not offered (OQ6).
- **Always expandable.** The model or a human can inline any operator and edit the core. If that
  were impossible, agents would fall back to the escape hatch.
- **A program names its catalog version.** An operator's meaning is its expansion, so the same
  text means something else after a definition changes. The tool call carries the catalog
  version (a content hash), the canonical form of a program is the pair (text, version), and a
  stored program is re-checked when the version moves.
- **Hygienic names are unwritable.** Names an expansion introduces (`rk` above) are printed in a
  lexical class the surface grammar does not accept in user programs, so an inlined expansion
  cannot collide with a caller's column.

### 6.3 Standard library (target, ~35)

| Family | Operators |
|---|---|
| Per-group selection | `latest_per`/`first_per`, `top_n_per`, `dedupe`, `nth_per` |
| Per-row over related rows | `share_of_total`, `rank_within` (nest is core expression syntax, §5.6) |
| Time series | `bucket`, `fill_gaps`, `running`, `rolling`, `period_over_period`, `as_of` |
| Events | `sessionize`, `streaks`, `funnel`, `cohort` / `retention` |
| Reshape | `pivot`, `unpivot`, `explode`, `flatten_json` |
| Hierarchy / graph | `reach` (closure), `ancestors` / `descendants`, `path` (cycle-safe) |
| Set comparison | `diff` (two relations or snapshots), `has_all` (relational division), `reconcile` |
| Retrieval | `similar` (vector), `match` (full-text), `hybrid_rank` — backed by the existing HNSW/FTS indexes |
| Inspection | `profile`, `sample`, `peek` (`expect` is core) |
| Writes (go through §5.7) | `upsert`, `replace_where` |

Division, sessionize and cohort retention are where SQL is longest and most error-prone, so they
are the first to try (§12, Ph3).

`has_all` illustrates why semantics must be a parameter, not a default: relational division over
an **empty** target set is vacuously true for every row. `has_all` requires `if_empty: all | none |
error`. It is defined by quantification, as in Rel (`forall`) and Tutorial D (`IMAGE_IN` +
`IS_EMPTY`; its authors propose dropping `DIVIDEBY` as hard to understand): `has_all(S)` is "for
every p in S, `has(p)`". Formulations disagree on the empty divisor (`NOT EXISTS` returns every
dividend, a `COUNT`-based form returns none), which is why `if_empty` is required.

Two more operators whose semantics engines disagree on, so each parameter is required. `as_of`
takes a direction (`backward` | `forward` | `nearest`), a tie-break, a keep mode (inner or left)
and a null-fill policy, and states which timestamp is projected (kdb+ `aj` returns the left time,
`aj0` the right). `reach` returns the *set* of reachable endpoints, which always terminates (SPARQL
`+` semantics); `path` enumerates paths and must name a mode (`acyclic` | `trail` | `simple`) and a
bound, with a tie-break for shortest.

**Not every entry is a macro.** Four families in the table are not definable over the core, so
they are entries in the canonical function table, not catalog macros, and rule 4 below does not
apply to them:

- `explode` and `flatten_json` are set-returning functions, used through `from` or `apply`.
- `similar` and `match` are index-backed access paths.
- `sample` is nondeterministic unless it is given `seed:`; without one it is spelled
  `sample any`.
- `pivot` takes an explicit list of values (`values: ['a', 'b']`), so its output schema is known
  before it runs (P3). A pivot over values not known in advance is two programs: read the
  distinct values, then pivot.

### 6.4 Admission rule

An operator enters the standard library only if **all** hold:

1. It recurs.
2. Its SQL is five lines or more, or has a known pitfall (an F2 entry).
3. People name it in natural language.
4. It is a macro over the core: it adds no power, only a name, so its semantics are fully defined
   by its expansion. (The function-table entries listed in §6.3 are the stated exceptions.)

### 6.5 How the model finds them

- The core and the standard library's one-line signatures (~35 lines) are always in the prompt;
  they are stable, so cacheable.
- **Domain operators are retrieved per question** by matching `says` text, so the model sees only
  the few that are relevant (an operator it doesn't need costs tokens and creates choice
  confusion). No study has tested retrieval of definitions by natural-language description; every
  positive result supplies them wholesale. This is an experiment in Ph3, not an assumption.
- **A miss is loud.** A semantic layer scored 0% on questions outside its model while plain
  text-to-SQL won on hard multi-hop questions (survey S9), so a question the loaded pack or
  operators do not cover returns `not_modeled` with the nearest operators and the core fallback,
  instead of the nearest operator being used anyway. This is a retrieval threshold, so it
  lowers the rate of confident wrong operators and cannot make it zero; Ph3 measures it.
- **Definitions do not replace looking at the data.** One study found a semantic layer made
  investigator-style agents stop inspecting data and lose accuracy, so value grounding (§8.2) and
  prefix inspection (§8.3) stay available whatever is loaded.
- **Agents may propose operators.** If the same expansion recurs across generated queries it
  becomes a candidate with a drafted `says`, `ensures` and `tests`, for a person to approve. The
  catalog grows from use.

### 6.6 Native implementations

A standard operator is more than a macro. It can carry a **purpose-built physical algorithm** that
the planner uses instead of the expansion. SQL engines must pattern-match `ROW_NUMBER() … = 1` to
recover "argmax per group"; here the engine is *told*. Because the program is machine-written, a
larger operator vocabulary costs no human learning time, so each recurring pattern can earn its
own algorithm. (The limit on vocabulary is the model's selection accuracy, R2, which the retrieval
in §6.5 addresses.)

Candidate algorithms. All are standard techniques; each still has to be fitted to the target engine's executors.

| Operator | Native algorithm | What the expansion does instead |
|---|---|---|
| `latest_per`, `first_per`, `dedupe` | one pass keeping a running argmax per key; or an index skip-scan when an index on (key, by) exists | `RANK()` over every row, then filter |
| `top_n_per` | bounded heap per key | full sort of each partition |
| `sessionize`, `streaks` | one pass over (key, time)-ordered input with a gap state machine | two window passes (`LAG`, running sum) |
| `fill_gaps` | merge the sorted input with a generated spine | `generate_series` cross join plus left join |
| `as_of` | sorted-merge ASOF join | lateral top-1 per row, or a range join |
| `has_all` (division) | count the distinct matched divisor elements per candidate and compare with the divisor's size; only once null divisor elements are handled as the expansion does | doubly nested `NOT EXISTS` |
| `rolling`, `running` | prefix sums for exact types (integer, decimal); a monotonic deque for min/max; floats re-add per frame or use compensated summation | re-evaluating the frame |
| `funnel`, `cohort` | per-key state machine in one pass | self-joins or several windows |
| `reach`, `path` | semi-naive BFS with a visited set and cycle guard | generic recursive CTE |
| `diff` | sort-merge or hash compare keyed by a row hash | `FULL JOIN` plus per-column comparison |

**Contract.**

1. **The expansion is the reference semantics (P10).** A native implementation returns the same
   bag of rows, the same schema and the same failures (an operator with `ties: error` still
   errors on a tie). Two cases where a textbook algorithm does not:
   - **Floats** (computed in IEEE doubles). Prefix sums over {1e308, 1e308, 1, 2, 3, 4} with a
     window of 3 give `inf, inf, nan, nan` where re-evaluating each frame gives `inf, 1e308, 6,
     9`; over {1e16, 1, 1, 1} with a window of 2 they give 0 where the answer is 2. A native
     algorithm may not reorder floating-point arithmetic.
   - **Nulls** (PostgreSQL 17). With a null in the divisor, division by double `NOT EXISTS`
     returns nobody and the counting form returns two customers.
2. **Differential testing is the conformance gate.** Native vs. expansion on fixture and generated
   data, including null-heavy, tie-heavy, empty and skewed inputs, floats near overflow and with
   catastrophic cancellation, and nulls in every key and divisor position; a difference blocks the
   release. This matters especially in an engine with more than one execution path for the same
   operator (streaming and materializing, row and columnar), where copies of one semantics are
   known to drift apart; a native operator must not become another unverified copy.
3. **The expansion is always a valid fallback**: for an engine path without a native
   implementation, and for any operator while it is being developed. Where an engine has separate
   execution paths (row and columnar, say), each operator declares which paths have a native
   implementation.
4. **The operator supplies cardinality and cost estimates** to the optimizer. A `RANK` + filter
   expansion is opaque to estimation; an operator node is not.
5. **A native implementation earns its place by measurement (M8).** If it does not measurably
   beat its expansion on representative data, delete it and keep the expansion.

Planner work: a logical node that carries the operator name, its arguments and its expansion
(§4.2, L2), so the planner can choose between the native and expanded forms by cost, and every
rewrite rule that applies to core still applies to the expansion.

**Sequencing.** Native algorithms are in scope (D4) but come after the language has passed its
gates (Ph5), because they do not bear on whether models write Pipette better than SQL. Each one
multiplies across an engine's execution paths, so the list above is a menu, taken
one operator at a time by M8. The same operator node could later be produced from SQL by
recognizing the pattern, which would give SQL users the algorithm too.

### 6.7 Domain packs and embedded sublanguages

The core is the base (decision D5). Domain-specific languages enter in two forms, and both
compile to core:

1. **Domain packs: vocabulary, not syntax.** A bundle of catalog entries for one domain:
   relationships, measures, predicates, operators, value vocabularies, `says` text, worked
   examples and tests (for example a subscription-billing pack: `mrr`, `churned`,
   `active_subscription`, `retention`). A pack is loaded per question by the retrieval in §6.5, so
   the model sees that pack's signatures and examples, not the whole catalog. This is the
   semantic layer, and it is where I expect most of the domain gain to come from.
2. **Embedded sublanguages: syntax, only when it earns it.** A typed sub-grammar inside the
   single grammar whose boundary is a relation: relations in, a relation out, expanding to core.
   Candidates are places where SQL is clumsy and an established notation exists: graph path
   patterns (`(a)-[:KNOWS*1..3]->(b)`, as in SQL/PGQ and GQL), time and calendar expressions
   (`last(90d)`, `fiscal_quarter(-1)`), event-sequence patterns (`signup -> activate within 7d ->
   purchase`) and measure formulas. Each must expand to core, keep source spans for diagnostics,
   have a natural-language template, pass the §6.4 admission rule, and **beat its equivalent
   operator form on M1, M2 and M4** (run as a variant of the A3/A4 arms in §11.3).

Proposals that make this concrete: `catalog_definitions.md` (definitions as text that the model reads, the first step),
`column_facts.md` (facts about columns and definitions, in the core),
`accounting.md` (the first pack, optional and outside the core) and `business_analytics.md` (sales metrics, and what a
second SQL dialect needs).

A pack can also declare a **profile**: the subset of operators it exposes (for example a read-only
analytics profile with no writes, or a time-series profile with `as_of` and `rolling`). A smaller
grammar means a shorter prompt and tighter constrained decoding (§7.3).

**What we avoid:** independent DSLs with their own semantics, parser or error model. Each one costs
prompt budget, forfeits the training prior, needs its own constrained grammar, and cannot compose
with the others: "customers whose referral network churned" needs one algebra under both the graph
and the billing vocabulary. A single closed algebra is also what lets verification, translation,
effect plans and native algorithms (§6.6) be built once.

---

## 7. Surface syntax

### 7.1 Canonical grammar

- A **small context-free grammar**, generatable from the live catalog: the set of legal table,
  column, relationship, operator and enum-value tokens at each position is known.
- **Structural words are few, positional, and never make a name unusable (P6).** Draft 0.3 said
  "no reserved words" and its own examples contradicted it: `keep except x`, `join keep_left
  shipment`, `take any n` and the words `and`, `in`, `as`, `on` are ambiguous against a column
  or relationship of the same name. The rule is now:
  - Stage heads are recognized after `|`. Inside a stage a fixed set of marker words is
    recognized (`as`, `except`, `on`, `via`, `by`, `any`, `and`, `or`, `not`, `in`, `is`, the
    `how` words, argument names before `:`).
  - An identifier that collides with a marker in that position is written double-quoted
    (`keep "except"`). The canonical printer quotes exactly those, and the validator's fix for a
    collision is the quoted form.
- **A pipeline used as an argument is parenthesized.** `in: (product | filter … | keep sku)`.
  Draft 0.3's E6 left it bare, which parses only by looking ahead to the next `name:`.
- **Identifiers resolve against the catalog.** No case folding. (Whether to use short catalog
  handles instead of names is OQ8: shorter, but loses the semantic prior of real names.)
- **One canonical print form** for each program and catalog version (G7): whitespace and
  quoting are normalized.

### 7.2 Skins

Because the language is produced by machines, the notation is a **lexer table over the one
canonical grammar**. We can render the same program in different skins and measure them:

| Stage | Keyword skin (this doc) | RA-Greek skin (illustrative) | ASCII-sigil skin |
|---|---|---|---|
| filter | `filter` | `σ` | to design |
| keep | `keep` | `π` | |
| derive | `derive` | `ε` | |
| group | `group` | `γ` | |
| join | `join` | `⋈` | |
| sort | `sort` | `τ` | |
| distinct | `distinct` | `δ` | |
| take | `take` | `λ` | |
| fixpoint | `fixpoint` | `μ` | |

Example, the same program in two skins:

```
orders                                         orders
| filter placed_at in last(90d)                | σ placed_at in last(90d)
| join customer                                | ⋈ customer
| group customer.region : n = count()          | γ customer.region : n = count()
```

Expectations to *test*, not assume:

- Rare Unicode symbols cost more tokens than keywords on every tokenizer measured: about 1.3–2.95
  per symbol and 2–4 for RA glyphs such as ⋈, against about 1.2 for English keywords (survey S5).
  Claude's tokenizer is not public, so confirm with E0 (§11.5, needs no model run). The keyword
  skin is the default and the Greek skin is the underdog.
- The textbook RA symbols have some training prior; novel glyphs have none.
- Most tokens in a real program are identifiers and literals, not stage heads. Intent operators
  and implicit structure save far more than shorter keywords.

### 7.3 Constrained decoding

With a small grammar and a catalog-derived vocabulary, decoding *can* be constrained so a
nonexistent column, an enum value outside the column's known set, or a write operator for a
read-only credential cannot be generated. The evidence limits how much to lean on it (survey S2):
the gain is large for small models (+13 EX points at 0.5B, about +1 at 7B), frontier models already
rarely emit invalid names, hosted APIs mostly do not expose constrained decoding, and it does
nothing about guessed *values*. So the same closed-world check also runs **after generation** as a
validator that returns nearest-name candidates (§8.1), and value retrieval (§8.2) carries the F3
load for frontier models. A small grammar is still worth having wherever constraint is available.
(Prior art for SQL: PICARD.)

---

## 8. The agent loop

### 8.1 Structured diagnostics (F4)

Every error is data: a kind, a source span, what was found, candidates, and an applicable edit.

```json
{"kind": "unknown_column", "span": [41, 51], "got": "order_date", "in": "orders",
 "candidates": [{"name": "placed_at", "type": "timestamp", "score": 0.82}],
 "fix": {"replace": [41, 51], "with": "placed_at"}}

{"kind": "unknown_value", "span": [73, 82], "column": "orders.status", "got": "Shipped",
 "candidates": ["shipped", "shipped_partial"]}

{"kind": "fanout", "span": [96, 111],
 "message": "sum(total) is over orders, which the to-many join to items multiplied",
 "fixes": ["aggregate orders before the join", "use a nest: sum(orders.total) per customer"]}
```

**Observations.** A successful result carries an `observations` list beside the rows (P12): each
policy the program stated or the engine applied, with what it did on this data.

```json
{"observations": [
  {"kind": "null_policy", "span": [52, 65], "policy": "?? 0", "rows": 37, "of": 1204},
  {"kind": "tie_at_cut", "span": [140, 171], "policy": "keep", "tied_rows": 2},
  {"kind": "if_empty", "span": [88, 120], "policy": "none", "applied": false}]}
```

This is what makes a required argument more than a relocated guess: the agent sees that a choice
mattered and can ask the person, and the host can show it without waiting for back-translation
(Ph6).

**Turn accounting.** Every rejection by the validator is a round trip. §11 counts them as repair
turns, so a rule that is right but chatty shows up in M3, M4 and M9.

### 8.2 Value grounding (F3)

String literals are checked against the column's known values. This needs per-column value
summaries (the full set for low-cardinality columns, top-k otherwise). Whether an engine's optimizer
statistics already hold enough of this is to be checked in Ph1. A mismatch is the second diagnostic
above, not an empty result.

Retrieving real values lifted field-value accuracy from 48.7% to 71.7% across nine 2026 frontier
models on Jira JQL, and guessed literals are a top error class in KQL, ES|QL and SPARQL (survey
S2), so this is where the F3 effort goes.

Two limits on this channel:

- **Candidates are data written by whoever wrote the rows.** They come back as typed fields with
  a length cap, never as prose, and the host must not treat them as instructions. The same holds
  for an effect plan's `sample`. This is a larger injection surface than catalog `says` text,
  which only reviewed authors write.
- **Value summaries obey column privileges.** Optimizer statistics are collected without regard
  to who is asking, so candidates are drawn only from columns the caller can read.

### 8.3 Inspect a prefix (P3)

Every stage has a known output schema. `peek`, `sample n` and `profile` run a prefix and return
its schema, a few rows, and column statistics, so the agent checks a join before building on it.
Google's pipe-syntax paper prototypes `DESCRIBE` (intermediate schema) and `ASSERT` stages, and
Snowflake found that executing pipe prefixes improved self-consistency by 1–10 points.

### 8.4 Result shaping

Context is the scarce resource. A result returns a schema header, the first N rows in a compact
form, and `truncated` plus summary statistics when it is larger. The caller passes a token budget;
a bare dump of 10,000 rows is never the default.

**No silent truncation, caps or dedup.** Implicit limits are a recurring trap (ES|QL's 1,000-row
default, PPL's subsearch cap, Datomic Pull's first 1,000 values, Splunk's auto-finalized
subsearches). Any cap that applies is reported in the result (`truncated`, the cap, and the total
when known); there is no default cap that goes unreported.

### 8.5 Cost and effect before running

`explain` returns estimated rows and bytes scanned, so "this will touch 3 billion rows" is known
before it runs. Writes return an effect plan (§5.7).

---

## 9. Translation backends

All backends consume the typed core AST (after expansion), so they agree by construction.

| Target | Used for |
|---|---|
| **PG-dialect SQL** | L0 execution; a human-readable audit view; the baseline for equivalence tests |
| **Natural language** | human verification and a second-model check "does this say what was asked?". Uses operators' `says` templates, so catalog operators read as one phrase |
| **Relational algebra** | normalization, equivalence checking, and teaching |

**Substrait** is a possible export for the subset it covers, and engines increasingly read it. It is not the canonical IR: Substrait has no recursive relation, no as-of join and no
null-aware anti-join flag, and none of the plan formats surveyed (Substrait, Calcite, DataFusion,
Ibis) offers a canonical form for equivalence checking, so that stays in-house (survey §3.4).

**The SQL backend is a correctness risk, not a formality.** SQLGlot defaults to best-effort
translation, Calcite's SQL generator still emits wrong SQL, and Ibis shipped a silent Postgres
as-of bug for several versions (survey S11). The backend therefore targets one dialect first (PostgreSQL's), raises on any construct it cannot translate faithfully, and is
covered by per-operator differential tests against hand-written SQL on fixtures (R7).

**Round-trip check.** NL → Pipette → NL' should preserve meaning; divergence is flagged to the
agent *before* execution. M7 measures how reliable this is.

---

## 10. Worked examples

Assumed schema: `customer(id, name, region, created_at)`,
`orders(id, customer_id → customer, placed_at, status, total)`,
`items(order_id → orders, sku, qty, price)`. Relationships derived from the FKs:
`orders.customer` (to-one), `customer.orders` (to-many), `orders.items` (to-many). All columns
used are `NOT NULL` for brevity.

The SQL in E1–E4 and E6 was run on PostgreSQL 17.9 against a five-order fixture (2026-12-11) and
returned the intended rows, including E4's tie probe flagging the tied customer and E6 returning
every customer when the target set is empty and `if_empty` is not guarded. The pitfalls named in
§1 were checked the same way: `COUNT(*)` after a `LEFT JOIN` gives 1 for a customer with no
orders, `NOT IN` with a `NULL` returns no rows, a join to a to-many table distorts `SUM`, and
`SUM` over an empty set is null while `COUNT` is 0. The fixture is the seed of the Ph0 trap suite
(§11.2).

### E1. Top regions by revenue

```
orders
| filter placed_at in last(90d) and status = 'shipped'
| join customer
| group customer.region : revenue = sum(total), n = count()
| take 5 by revenue desc ties: keep
```

```sql
SELECT c.region, SUM(o.total) AS revenue, COUNT(*) AS n
FROM orders o JOIN customer c ON c.id = o.customer_id
WHERE o.placed_at >= now() - interval '90 days' AND o.placed_at <= now()
  AND o.status = 'shipped'
GROUP BY c.region
ORDER BY revenue DESC
FETCH FIRST 5 ROWS WITH TIES;
```

### E2. Customers with no order in the last 90 days

```
customer | filter lacks(orders | filter placed_at in last(90d))
```

```sql
SELECT c.* FROM customer c
WHERE NOT EXISTS (SELECT 1 FROM orders o WHERE o.customer_id = c.id
  AND o.placed_at >= now() - interval '90 days' AND o.placed_at <= now());
```

Removed pitfalls: `NOT IN` with a null; the `LEFT JOIN … IS NULL` form with the date filter in
the wrong clause.

### E3. Per customer: order count and revenue, including customers with none

```
customer
| derive n_orders = count(orders), revenue = sum(orders.total) ?? 0
| keep name, region, n_orders, revenue
```

```sql
SELECT c.name, c.region,
  (SELECT COUNT(*) FROM orders o WHERE o.customer_id = c.id) AS n_orders,
  COALESCE((SELECT SUM(o.total) FROM orders o WHERE o.customer_id = c.id), 0) AS revenue
FROM customer c;
```

`sum(orders.total)` over no orders is null. The `?? 0` states the policy, and the result's
`observations` report how many customers it applied to; `count` is 0 without help.

### E4. Latest order per customer, failing on ties

```
orders | latest_per(key: customer_id, by: placed_at, ties: error)
```

Expansion (core):

```
orders
| window rk = rank() over (partition customer_id order placed_at desc)
| filter rk = 1
| keep except rk
| expect unique(customer_id)
```

```sql
WITH ranked AS (
  SELECT o.*, RANK() OVER (PARTITION BY customer_id ORDER BY placed_at DESC) AS rk
  FROM orders o)
SELECT id, customer_id, placed_at, status, total FROM ranked WHERE rk = 1;
-- expect unique(customer_id): the SQL backend adds a probe (customers with >1 row
-- in the result); an in-engine plan node would check it inline.
```

### E5. A previewable write

```
users | filter last_login < now() - 2y | delete
```

Returns the effect plan in §5.7, not a deleted table. `commit '<token>'` applies it.

### E6. Customers who bought every product in a category

```
customer
| filter has_all(orders.items.sku,
                 in: (product | filter category = 'tools' | keep sku),
                 if_empty: none)
```

```sql
SELECT c.* FROM customer c
WHERE EXISTS (SELECT 1 FROM product p WHERE p.category = 'tools')   -- if_empty: none
  AND NOT EXISTS (
    SELECT 1 FROM product p WHERE p.category = 'tools'
      AND NOT EXISTS (
        SELECT 1 FROM orders o JOIN items i ON i.order_id = o.id
        WHERE o.customer_id = c.id AND i.sku = p.sku));
```

---

## 11. Evaluation plan

The question is empirical: *does a model do better with Pipette than with SQL, holding
everything else fixed?* Build the harness before the language.

### 11.1 Metrics

| ID | Metric |
|---|---|
| M1 | first-try execution accuracy (result-set bag equality vs. gold) |
| M2 | **silent-wrong rate**: executes, differs from gold |
| M3 | accuracy after ≤3 repair turns |
| M4 | total tokens to a correct answer (input + reasoning + output + repair) |
| M5 | share of tasks that use the escape hatch |
| M6 | invalid-program rate (parse / bind errors) |
| M7 | back-translation fidelity (judge model + human sample) |
| M8 | engine cost of an operator's native implementation vs. its SQL expansion on the same engine and data (wall time, bytes read, peak memory) |
| M9 | **false-alarm rate**: share of diagnostics raised on a program whose first form already returned the gold answer |

### 11.2 Data

- **Public:** BIRD and Spider 2.0, for comparability only. Their gold labels are unreliable (52.8%
  of BIRD Mini-Dev and 62.8% of the public-gold Spider 2.0-Snow items had annotation errors in a
  2026 audit), so we report them next to the trap suite, never instead of it.
- **Trap suite (new, the important one):** questions over 3 schemas with hand-verified answers,
  where the *naive* SQL runs and returns a plausible wrong answer: fan-out, outer-join counts,
  ties, nulls, empty-set division, `LIMIT` without order, stale-literal case. Public benchmarks
  under-measure F2; M2 is only meaningful here.
  - **Written blind.** The author (a person, or a model session) has not read this design and
    works from failure-class names in the literature and the survey's catalog of silent defaults
    (§4 there). A suite written by the language's designers against its own rules favours it by
    construction.
  - Each answer is audited, and each task is graded on **several fixture instances** (a
    metamorphic check): a query that matches on one instance and not another was right by
    accident. Held-out inputs rejected 15–17 candidates per run in DatalogBench that were exact
    on the demo instance.
  - The schemas declare `NOT NULL` as sparsely as production schemas do, or N1's cost is
    understated.
- **Non-trap workload:** ordinary questions on the same schemas, matched in number. It measures
  the tax of a new language and strict rules where nothing was wrong (M1, M4, M9).
- **Size.** About 200 trap questions over 8 classes is about 25 per class, which cannot resolve
  a small per-class difference. Ph0 runs a power calculation from the variance of the SQL arms
  and sets the suite size and the decision margin from it. Per-class results are descriptive.

### 11.3 Arms

| Arm | Language | What it has |
|---|---|---|
| A0 | SQL (PG) | raw database errors |
| A1 | SQL (PG) | structured diagnostics, value grounding and prefix inspection (a SQL-side adapter) |
| A1c | SQL (PG) | A1 + a pitfall checklist in the prompt: grain, ties, nulls, empty sets |
| A1r | SQL (PG) | A1c + the relationship catalog and written semantics in the prompt |
| A1s | **strict SQL** | A1r + a linter over the bound plan that raises N1, T1 and grain-based F-1 as structured diagnostics |
| A2 | Pipette, Ph1 subset (§12) | structured |
| A3 | A2 + standard library | structured |
| A4 | A3 + domain catalog | structured |
| S | A2 rendered in each skin | structured |

What each comparison isolates:

- A1 vs A0: the feedback channel.
- A1c vs A1: telling the model about the traps. Pipette's grammar and examples teach them, so
  the SQL arms must get the same information; the survey's BIRD-Persona result (0.561 to 0.889
  from stating grain, ties and nulls) is this arm.
- A1s vs A1r: the rules.
- **A2 vs A1s: the language.** This is the gate. Draft 0.3 compared A2 with A1, which would have
  credited the language for what the rules and the relationship catalog did.

### 11.4 Controls

- At least two model families and two sizes; paired bootstrap confidence intervals per metric.
- **Equal information per arm.** Fixed prompts per arm, with the Pipette grammar and examples
  matched by the A1c checklist and SQL few-shot examples that cover the same cases.
- **Prompt size is a factor, not a constant:** run each arm at several documentation sizes (for
  example 0, 5 and 20 examples; short and full grammar), per model, because documentation can
  cost the strongest model about 10 points while helping weaker ones (survey S4).
- **One turn budget for every arm.** A validator or linter rejection counts as a turn exactly
  like a database error, with the same cap. Otherwise the arms with more checks get more
  reflection passes and M3 is not comparable.
- Report first-try and with-retries numbers separately: novel languages show a large first-try
  gap that examples and retries largely close (TypeDB's own benchmark: 24.8% first try against
  SQL's 62.4%, then 92.3% against 82.9% with a skill, examples and retries; vendor-run).
- **Pre-register the decision margin before running**, from the Ph0 power calculation: M2
  improves by that margin at equal-or-better M1 on the trap suite, with no loss on the non-trap
  workload. Proceed past Ph1 (§12) only if A2 beats A1s by it.

### 11.5 E0: tokenizer study (no model run)

Render a fixed program set in each skin, count tokens with each target tokenizer. This takes an
afternoon and settles the Greek-vs-keyword token question with data.

---

## 12. Phasing

| Phase | Deliverable | Exit criterion |
|---|---|---|
| **Ph0** | Eval harness; blind trap suite and non-trap workload; SQL arms A0, A1, A1c, A1r and A1s (the strict linter, prototyped over the SQL AST and catalog); E0 tokenizer study; power calculation | Baselines recorded in this doc; margin pre-registered; **gate G0** judged |
| **Ph1** | A **subset** of the core: `from`, `let`, `filter`, `derive`, `keep`, `group`, `join`, `sort`, `take`, `expect`, `has`/`lacks`, per-row aggregates over relationships; grammar, parser, typed AST, **L0 SQL backend**, key inference, FK-derived relationships, diagnostics and observations, keyword skin | Example set (§10) translates; semantic tests match SQL gold on fixtures; **gate G1**: A2 vs A1s judged against the margin |
| **Ph1b** | The rest of the core: `window`, `apply`, `distinct`, `combine`, `fixpoint`, `values`, parameters | Feature checklist (G4) covered; M5 measured |
| **Ph2** | Skins; catalog-derived grammar for constrained decoding; value grounding | Skin results in; invalid-program rate (M6) measured with and without constraint |
| **Ph3** | Operator catalog: definition format, expansion, versioning, tests, retrieval by `says`; first 8 operators (`latest_per`, `top_n_per`, `has_all`, `sessionize`, `period_over_period`, `fill_gaps`, `as_of`, `cohort`) | A3 vs A2 on the trap suite |
| **Ph4** | Engine integration: L1 lowering, `expect` node, effect plans + commit tokens and commit policy, branch mode, the MCP tool | Preview/commit works end-to-end on a branch through the MCP tool |
| **Ph5** | L2: operator nodes in the planner and native implementations for the first operators (§6.6) | Each native operator passes differential testing and beats its expansion on M8, or is dropped |
| **Ph6** | NL and RA backends; equivalence checking; agent-proposed operators | M7 fidelity measured |

**Gate G0 (after Ph0).** If strict SQL (A1s) leaves less silent-wrong headroom than the
pre-registered margin, the language is not needed for those classes: move the linter into an engine's
binder as a strict mode for every front-end, ship the feedback channel and relationship catalog
on the SQL side, and stop or narrow Ph1 to what the linter cannot do.

**Gate G1 (after Ph1).** If A2 does not beat A1s by the margin, the language is not the lever.
The Ph0 deliverables are then the product.

Either way the strict linter and the SQL-side adapter are kept: they are useful to agents that
write SQL, which will remain most of them.

---

## 13. Risks and open questions

### Decisions (2026-12-11)

- **D1. N1 is an error in agent mode** (OQ1). The failure it prevents is silent, so a warning
  would be ignored. **0.4 proposes a change (W2):** still an error in agent mode, but raised
  when nulls actually reached an unacknowledged site on this run, with the count, instead of on
  every nullable operand. The owner approved the 0.3 form; this needs their review.
- **D2. Relationships:** FK-derived by default, explicit declarations for the rest, and
  agent-proposed relationships that need human approval before they enter the grammar (OQ2; §5.5).
- **D3. Transport: an MCP tool first** (OQ6, transport half). L0 emits SQL text, so no
  wire-protocol change is needed. Until the tool exists the harness calls the compiler
  in-process (§4.3).
- **D4. Native algorithms for operators are in scope** (G8, P10, §6.6), under the contract that
  the expansion is the reference semantics and the test oracle, and that a native implementation
  is kept only if it measurably beats the expansion (M8).
- **D5. The core is the base; domain-specific languages are packs and embedded sublanguages that
  expand to it** (§6.7). No independent DSL with its own semantics, parser or error model.

### Survey-driven revisions (proposed in 0.3; not yet reviewed)

These come from `pipette_survey.md` §1 (S1–S11) and are my proposals, not decisions.

- **V1.** The keyword skin is the default; the Greek skin is the underdog (§7.2, S5).
- **V2.** P11: a familiar name keeps its familiar semantics (§3, S3).
- **V3.** Constrained decoding is one tool, not the strongest lever; the closed-world check also
  runs after generation, and value retrieval carries F3 (§7.3, §8.2, S2).
- **V4.** No silent truncation, caps or dedup anywhere in results (§8.4, S7).
- **V5.** `on` joins state their cardinality; cardinality is derived from constraints and
  verified; the fan-out check rejects with a named fix in agent mode (§5.5, §5.6, S8).
- **V6.** `lacks` is `NOT EXISTS`; `fixpoint` raises at its cap and needs a cycle policy;
  `as_of`, `reach`, `path` and `has_all` take required parameters (§5.3, §6.3, S10).
- **V7.** Domain packs return a loud `not_modeled` on a miss, and value grounding stays
  available (§6.5, S9).
- **V8.** Evaluation: audited gold, several fixture instances per task, prompt size as a factor,
  first-try and with-retries reported separately (§11, S4, S6).

### Review-driven revisions (proposed in 0.4; not yet reviewed)

From an independent design review on 2026-12-11. Every claim marked "PostgreSQL 17" in this doc
was run by the reviewer and re-run separately on a fresh instance.

- **W1.** The gate is A2 against strict SQL (A1s), not against A1; three SQL arms added; trap
  suite written blind; a non-trap workload and M9; one turn budget; a power calculation (§11).
- **W2.** N1 rewritten: null-sensitive sites now include group keys and aggregate arguments, the
  run counts affected rows, and the failure is raised when the count is above zero. `known(x)`
  and the two-valued claim are withdrawn (§5.4). Changes D1.
- **W3.** F-1 rewritten on grain, with key inference, named `count`, window aggregates covered
  and duplicate-insensitive aggregates exempt (§5.6).
- **W4.** P12 and `observations`: a stated policy is echoed with what it did (§3, §8.1).
- **W5.** `window` has no default frame; `combine` matches by name; `distinct on` follows the
  `take` rule; order does not flow through operators; `fixpoint` body must be monotone (§5.3,
  §5.4).
- **W6.** `latest_per` takes `nulls`, and `break(cols)` must reach a key (§6.2).
- **W7.** "No reserved words" replaced by positional markers plus quoted identifiers;
  single-quoted strings; parenthesized pipeline arguments; aliases; `scalar(…)`; `case` (§5.4,
  §5.5, §7.1).
- **W8.** Coverage: parameters, aggregate conditions and ordered aggregates, `transaction`
  blocks with returned rows (§5.2, §5.4, §5.7).
- **W9.** Catalog: function-table entries separated from macros; `pivot` needs its values;
  programs name a catalog version; `not_modeled` is a threshold, not a guarantee (§6.2–§6.5).
- **W10.** Native algorithms keep D4 but are sequenced after the gates; the conformance gate
  gains float and null cases (§6.6).
- **W11.** Security: token binding and commit policy, grammar scoping is not authorization,
  value-grounding limits, definition review (§5.7, §6.2, §8.2; R9–R12).
- **W12.** Ph1 builds a subset of the core; gates G0 and G1 (§12).

### Risks

- **R1. Training prior.** Models have seen far more SQL than any new language. The structural
  gains must exceed the unfamiliarity cost. Mitigations: familiar vocabulary (`filter`, `group`,
  `join`, `sort`, `take`), grammar plus examples in the prompt (sized per model, because documentation can hurt the
  strongest model, survey S4), post-generation validation. The evidence is mixed: novel languages
  lose first-try accuracy (TypeQL 24.8% vs. SQL 62.4%, vendor-run) and regain much of it with
  examples and retries. §11 is the test.
- **R2. Operator misselection.** `latest_per` vs `top_n_per` is F2 one level up. Mitigations:
  required arguments, `ensures`, back-translation, and measuring it in Ph3.
- **R3. Leaky abstraction.** If an operator almost fits and cannot be inlined and edited, models
  use the escape hatch and lose the guarantees. Mitigation: always-expandable (§6.2), and M5
  tracks escape use.
- **R4. Catalog sprawl.** Domain operators multiply and rot. Needs ownership, versioning and
  tests that run on schema change (OQ4).
- **R5. Escape hatch erodes guarantees.** `sql'…'` output must declare its schema and is marked
  `unchecked`; its use is counted.
- **R6. Native implementations drift from their expansions.** Mitigation: differential testing as
  a release gate, and deleting any native implementation that does not beat its expansion on M8
  (§6.6).
- **R7. The SQL backend emits wrong SQL.** Transpilers do (SQLGlot's best-effort default,
  Calcite's SQL generator, an Ibis as-of bug). Mitigation: one target dialect first, raise on
  anything not translatable faithfully, per-operator differential tests against hand-written SQL
  (§9).
- **R8. Hand-declared relationships and cardinalities are wrong.** Every BI layer surveyed trusts
  them, and a wrong declaration gives silent wrong answers. Mitigation: derive from constraints,
  verify against the data, and mark the rest `unverified` (§5.6).

- **R9. Injection through data.** Value-grounding candidates and effect-plan samples carry text
  written by whoever wrote the rows. Mitigation: typed, length-capped fields; hosts never treat
  them as instructions (§8.2).
- **R10. Statistics leak values.** Candidates drawn from optimizer statistics can expose a column
  the caller cannot read. Mitigation: privilege check on every summary (§8.2).
- **R11. A catalog definition is code that runs as the caller.** Mitigation: authoring is a
  privilege, definitions are reviewed, audit views show the expanded core (§6.2).
- **R12. Two-phase writes that one principal can complete.** Mitigation: commit policy with
  thresholds and a second principal; tokens bound to principal, program, catalog version and
  snapshot (§5.7).
- **R13. A fourth front-end to maintain.** Every new SQL feature and function needs a Pipette
  spelling, a lowering and diagnostics. Mitigation: the Ph1 subset, one canonical function table
  shared with the binder, and gates G0/G1 before the cost is taken on.
- **R14. The rules cost more than they save on ordinary questions.** A strict rule that fires
  where nothing was wrong costs turns and tokens. Mitigation: M9 and the non-trap workload.

### Open questions

- **OQ1. Null rule N1 cost.** How often the null-count probe is over budget and N1 falls back to
  the static rule; how much repair traffic `null_effect` causes on nullable-heavy schemas (M9).
- **OQ2. Relationship declarations** (approach decided, D2). The declaration syntax; the evidence
  thresholds for a proposal; polymorphic and composite-key paths.
- **OQ3. Key inference.** How far keys can be tracked through `apply`, `combine`, `window` and
  catalog operators; how often grain comes out unknown and an `expect unique` is demanded; and
  reject-with-fix vs. auto-correcting symmetric aggregates.
- **OQ4. Catalog governance.** Who may define operators, how they are versioned, how their tests
  run when a table changes, how `says` stays truthful as expansions evolve.
- **OQ5. Bag vs. set default** (this draft keeps SQL's bags), and whether `distinct` should be
  implied anywhere. Rel and Datalog are set-based, and Rel argues bags are unnecessary; bags buy
  SQL fidelity, and crossing between the two needs `SELECT DISTINCT` and loses ORDER/LIMIT.
  Whichever we pick, avoid Cozo's hybrid (sets for relations, bags for aggregation) and keep
  aggregate grain explicit.
- **OQ6. Authorization** (transport decided, D3). Domain operators run with invoker's rights
  (§6.2); is that always acceptable? How the MCP tool's capability tiers map onto the grammar scoping
  of §5.7.
- **OQ7. Commit-token semantics.** §5.7 proposes re-running at a fresh snapshot and failing if
  the affected key set changed. Open: the cost of comparing key sets for large effects, and the
  interaction with the OCC/SSI conflict index.
- **OQ8. Names vs. short handles** for identifiers (token cost vs. semantic prior).
- **OQ9. Time semantics.** `last(90d)`: fixed 90×24h or calendar? Time zones? `now` pinned per
  program (§5.2) is a start. `time.md` proposes answers.
- **OQ10. Required arguments vs. asking.** T1 and the other required arguments make the model
  choose where the question did not say. `observations` report when the choice mattered (P12).
  Should the model also be able to return "ask the person" instead of a program?
- **OQ11. Function catalog.** Which functions the canonical table exposes and how each lowers per
  dialect.
- **OQ12. `apply` lowering** depends on the target engine's correlated-subquery and `LATERAL` support.
  Does L0 (SQL text) avoid the dependency, and does L1 need it?
- **OQ13. Catalog interchange.** Should relationship, measure and domain-pack definitions map to
  and from Apache Ossie (Open Semantic Interchange, spec 0.1.x) instead of a format of our own? It
  does not yet specify fan-out semantics.

---

## 14. What was built and measured (2026-12-12)

This section is a record, not a proposal. `README.md` is the reference for the
language as built; `eval/` holds the evaluation and its write-ups.

### 14.1 Built

A compiler from Pipette to PostgreSQL-dialect SQL (L0 in §12), a runner that executes the SQL and its
data checks in one read-only snapshot, and catalog introspection from a live server.

- Stages: `filter`, `derive` / `window`, `keep`, `group`, `join`, `sort`, `take`, `distinct`, `expect`;
  `let` bindings; sources `values` and `series`.
- Expressions: `has` / `lacks`, `scalar(...)`, `in (<pipeline>)`, `case`, `??`, durations and date
  literals, per-row aggregates over relationships, to-one navigation (`customer.region.name`),
  window functions.
- Not built: `apply`, `distinct on`, `combine`, `fixpoint`, parameters, writes and the effect plan
  (§8), the operator catalog (§6), constrained decoding, native algorithms (§6.6), the MCP tool.

### 14.2 Decisions made in code that differ from §0–§13

| Topic | Draft | As built | Why |
|---|---|---|---|
| Null rule (N1, D1) | An unacknowledged nullable operand fails when nulls reached it | Checked on the data by a probe; an inner `join` over a nullable link reports the rows it drops as an observation instead of failing | An inner join already says unmatched rows go; the failing form cost a repair turn on most joins and caught nothing |
| Nulls in a sort | Policy required | Nulls sort last in both directions unless `nulls: first` | SQL's default put a row with no value first in a descending `take` |
| Ties (T1) | `ties:` always required on `take` | May be omitted: the answer is withheld where rows really tie and it could show, and the rule is required where no check can run; a tie-break that is not provably unique is checked on the data | Removes the most common rejection without losing the guarantee |
| Relationship names | From the catalog | Also: in a `join`, a table name is accepted when exactly one relationship leads to it; a self-reference's inverse is named `<table>_by_<fk>` | Models reach for the table name; accepting it everywhere produced silent wrong answers, so it is limited to `join` |
| `scalar(T)`, `x in (T)` | Unspecified | Read the whole table, as SQL does; `has` / `lacks` and per-row aggregates read related rows | A bare table name correlating silently returned one row's answer for all |
| Sub-pipeline scope | Unspecified | A bare column is the inner row; the outer row must be qualified; comparing a column with itself is an error | The first review found bare names binding to the outer row |
| Literals | Value grounding from statistics (§5) | A text literal that matches nothing but has a case variant in the column stops the query (`value_spelling`); a decimal literal against a `real` column is cast to `real` | Both were silent empty answers on the benchmark |
| Window defaults | No default frame (W-series) | An ordered aggregate with no frame is a running total over rows; `first_value` / `last_value` see the whole partition; ties in the order are checked on the data | SQL's defaults lump tied rows and make `last_value` the current row |
| To-one navigation | Unspecified | Lowered to a `LEFT JOIN` on the block, falling back to a correlated sub-select once grouped | A relational-division query went from 40 s to under one |
| Text order | Not in the draft | Ordering by a text column that holds numbers or times of different lengths is stopped (`text_order`) | A model took the shortest lap time by text order |
| Keyword skin | Default (V1) | As drafted; no other skin was built or measured | |

### 14.3 What the evaluation showed

Models: Fable 5.2, Sonnet 5.5, Haiku 5.5, through one-shot calls with at most three turns and one
sample per question. Details and limits are in `eval/results/`.

- **Learnability (R1).** With an 800-word reference and no training, each model writes Pipette about
  as accurately as SQL. The design's main risk did not materialise.
- **Accuracy.** On the suite written for this evaluation (63 trap and 59 ordinary questions) Sonnet
  and Haiku answer all 122 correctly in both languages. On BIRD Mini-Dev, against answers corrected
  by a blind audit, Pipette and SQL are level: about 97% for Fable, 92% for Sonnet, 83% for Haiku.
  The gate in §11 (the language must beat SQL given the same rules and feedback) is **not met**.
- **The traps barely trap.** Current models rarely make the structural errors (fan-out, ties, null
  logic) the rules target: plain SQL scored 95–100% on the trap questions.
- **Cost.** Pipette programs are shorter than the SQL, but the reference adds about 1,400 prompt
  tokens per question, and Sonnet and Haiku need a repair turn on a few percent of questions.
- **The benchmark.** Two blind readers agree that 63 of BIRD Mini-Dev's 495 gold answers are wrong.
  Several are the errors this design refuses (joined rows counted for entities, sorting numbers as
  text). Prompt lines that state the benchmark's conventions raise the score against its gold and
  lower it against audited answers.

### 14.4 What this means for the plan

The evidence so far supports the fallback stated in §11: the value is in the catalog (relationships,
value lists), the data checks and the diagnostics, more than in the surface syntax, and those can be
applied to SQL as well. Untested and still open, in the order they would change that conclusion:
weaker or local models; schemas with no declared relationships and domain packs (§6); writes with
effect previews (§8), which SQL has no equivalent for.

