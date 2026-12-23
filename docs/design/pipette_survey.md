# Pipette: Survey of Query Languages and the LLM Evidence

**Status:** DRAFT 0.2 (2026-12-22; §3.5 and §3.6 added). Companion to `docs/design/pipette.md`.
**Method:** five research passes (pipelines and friendlier SQL; semantic layers and relationship
navigation; logic and relational theory; graph, time-series and plan formats; evidence on LLM
query generation). Each was told to look for evidence *against* the design as readily as for it.
**Reliability:** the entries are the research passes' readings of the sources (the main ones are
linked in §8). I did not re-open the primary sources, except for §3.5 and §3.6, which say what was read. Items marked *(unverified)* came from memory or
a search snippet. Benchmarks run by a vendor are marked *(vendor)*. Model generations matter:
**[old]** = pre-2024, **[24-25]** = GPT-4o/o1 class, **[26]** = current frontier. A 2024 result may
not carry over.

---

## 1. Findings that changed the design

| # | Finding | Evidence | Effect on Pipette (section of the design doc) |
|---|---|---|---|
| S1 | **Pipe syntax has no demonstrated accuracy benefit; the one controlled test is negative.** | Snowflake, BIRD transpiled to pipe SQL, ten open models 7B–405B with ~15k tokens of docs: 5–20 points *below* standard SQL, attributed to novelty. Google's claim that pipes are easier for LLMs comes with no data. No frontier-model test found. | The first draft's "FROM-first fixes F1" is unsupported. Keep pipes for the stronger reasons: every prefix is a valid, inspectable query (partial-execution voting added 1–10 points) and a left-to-right decoder can enforce column scoping only if FROM comes first. §1, §8.3 |
| S2 | **Constrained decoding helps small models, has little headroom on frontier models, and hosted APIs mostly don't expose it.** | GRID on Spider: +13 EX points at 0.5B, about +1 at 7B. gpt-5.5 produced 7 unparseable queries in 500. Retrieving real values lifted field-value accuracy 48.7% to 71.7% across nine 2026 frontier models (Jira JQL). | Demote §7.3 from "strongest single lever" to one tool among several. Lean on closed-world name checks after generation, nearest-name candidates in the diagnostic, and value retrieval. §7.3, §8.1–8.2 |
| S3 | **Familiar names with different semantics are where frontier models now fail.** | ES|QL [26]: gpt-5.5 had 7 syntax failures in 500, but 45% of Opus's base misses were join-key semantics that differ from SQL. KQL's default `join` is `innerunique` (an inner join with left-side deduplication). | New principle P11: a name shared with SQL keeps SQL's semantics. Where we differ, use a different word and a diagnostic. §3 |
| S4 | **Prompt documentation is not monotone.** | ES|QL skill docs added 9–11 points for three weaker models and cost the strongest about 10. A join-guidance tweak cut join errors 939→354 and raised "ambiguous reference" errors 120→706 with flat accuracy. | Every prompt or doc change gets a per-model regression run. "Grammar + 20 examples" is a hypothesis with an ablation, not an assumption. §11.4, R1 |
| S5 | **Rare Unicode symbols cost more tokens than keywords.** | Measured on open tokenizers: Unicode symbols 1.3–2.95 tokens each (mean 1.7–1.95 on cl100k/o200k/Qwen/Llama-3), RA glyphs (⋈ ⟕) 2–4, English keywords 1.15–1.25, ASCII operators about 1.0–1.2. Claude's tokenizer is not public. *(unverified for Claude)* | Default to the keyword skin. Keep the skin experiment, but the Greek skin is the underdog. §7.2 |
| S6 | **Gold labels are unreliable, and passing tests is a weak oracle.** | A 2026 audit found annotation errors in 52.8% of BIRD Mini-Dev and 62.8% of the public-gold Spider 2.0-Snow items. On Spark DataFrame tasks, 77 of 77 test-passing runs disagreed with the reference. In DatalogBench, held-out inputs rejected 15–17 candidates per run that were exact on the demo instance. | BIRD and Spider are for comparability only. Grade the trap suite on several fixture instances (metamorphic checks), with audited answers. §11.2, §11.4 |
| S7 | **Silent defaults are the recurring failure across every family** (see §4 below). | KQL, PPL, ES|QL, Splunk, dplyr, Polars, MongoDB, DuckDB, Django, Prisma, EdgeQL, DAX, Datomic, Rel, PartiQL, PromQL, ClickHouse, Logica. dplyr narrowed its join warning because one-to-many warnings were "too many false alarms", so soft warnings get ignored or removed. | Supports required explicit policies and N1 as an error (D1). Adds: no silent truncation or row caps, and no implicit dedup. §5.4, §8.4 |
| S8 | **Cardinality is hand-declared in every BI layer, and a wrong declaration gives silent wrong answers.** | LookML, Cube and Malloy trust declared relationships and primary keys. MetricFlow derives join legality from entity types and rejects fan-out. | A native database can derive cardinality from PK/FK/unique constraints and verify it against the data. Reject-with-a-named-fix is the agent-mode default. §5.6, D6 |
| S9 | **A semantic layer helps a lot but is not sufficient, and it can make agents stop looking at data.** | A 4 KB hand-written definitions document: +17 to +23 points (45–50% to about 68%), model tier irrelevant. dbt layer: 98–100% on modeled questions but 0% outside the model, where text-to-SQL won on hard multi-hop *(vendor)*. One study found a semantic layer made investigator-style agents stop inspecting data and lose accuracy. | Domain packs need a loud refusal path back to core, and value grounding stays separate from definitions. §6.5, §6.7, §8.2 |
| S10 | **Recursion and as-of joins are where SQL lowering silently breaks.** | Logica unrolls recursion to a fixed depth and can return incomplete answers. Engines disagree on as-of ties, inner vs left, and which timestamp is returned. ClickHouse fills unmatched as-of rows with type defaults unless `join_use_nulls` is set. | `fixpoint` raises when its cap is hit and requires a cycle policy. `as_of` takes explicit direction, tie-break, keep mode and null-fill. §5.3, §6.3 |
| S11 | **SQL-text lowering is riskier than it looks.** | SQLGlot defaults to best-effort translation. Calcite's RelToSql still ships wrong SQL (semi join to MySQL, ASOF crashes). Ibis shipped a silent Postgres as-of bug until 12.0. | L0 needs per-operator differential tests and raise-on-unsupported. One target dialect first (the one our own pipeline accepts) is safer than a multi-dialect transpiler. §4.2, R7 |

## 2. Findings that support the design

- **Silent semantic errors dominate.** Only about 3% of wrong SQL raised an execution error in one
  study (GPT-4o, OpenSearch-SQL, BIRD/Spider); a second put execution failures at about 15% of
  errors. About half the ES|QL misses were silent, and about 32% of its "ran but wrong" bucket was
  COUNT after a one-to-many join. PIPE-Cypher: 52% of wrong outputs were answer mismatches against
  5% parse errors. [24-26]
- **Written-down semantics are worth about a model-tier jump** (S9), and stating grain, ties and
  nulls in the question lifted SQL accuracy from 0.561 to 0.889 on BIRD-Persona (arXiv
  2611.28542, from the pipelines pass; not independently read). This supports required explicit
  policies (P5).
- **Value grounding matters.** Guessed literals are a top error class in KQL, ES|QL and SPARQL
  (75% of direct SPARQL queries hallucinated at least one IRI; retrieval cut it to under 9%).
- **Loud failure beats silent failure.** dbt's layer fails with errors where text-to-SQL returns
  plausible wrong numbers. TypeDB 3.15 (Nov 2026) replaced implicit optionals, which "silently
  change your query's answers", with an explicit `None` type: the same decision as rule N1.
- **Prefix execution helps.** Google's paper prototypes `ASSERT` and `DESCRIBE` stages, and
  executing pipe prefixes improved self-consistency by 1–10 points.
- **Feedback loops fix only visible errors.** With compile feedback, Datalog agents reached 83–87%
  versus 44–66% zero-shot (DatalogBench), yet held-out inputs still rejected candidates that were
  exact on the demo instance. TypeDB's benchmark harness retried only visible errors, so
  wrong-but-running queries were terminal. This is why effect plans, `expect`, and result-level
  diagnostics carry more weight than error-message prose.

## 3. Survey by family

### 3.1 Pipelines and friendlier SQL

| Language (status 2026-12) | Worth adopting | Trap | LLM evidence |
|---|---|---|---|
| **SQL pipe syntax `\|>`** (Google; BigQuery default-on Feb 2025; Spark 4.0, Databricks 16.2+, ClickHouse 26.8) | one `WHERE` anywhere replaces HAVING/QUALIFY; `AGGREGATE` emits keys plus aggregates; `ASSERT`, `DESCRIBE` prototyped; row order tracked as an operator property | semantics unchanged, so fan-out, NULL, ties untouched; Google dropped a separate WINDOW operator; tree-shaped queries map poorly | 5–20 points worse than SQL on BIRD (S1); no other data |
| **DuckDB friendly SQL** | `FROM t WHERE x`; `SELECT * EXCLUDE`; `COLUMNS()`; `ANTI JOIN`, `ASOF JOIN` | `ANTI JOIN` is not `NOT IN` (ignores right-side NULLs); `GROUP BY ALL` silently changes grain when the select list changes; `POSITIONAL JOIN` pairs by physical order | none found |
| **PRQL** (low-velocity maintenance) | `filter` by position; sort persists through the pipeline | roadmap revisits early choices; `s"..."` escape bypasses checking | none found |
| **Kusto / KQL** (Microsoft) | explicit join-flavor enum including `leftsemi`/`leftanti` | default `innerunique` join; `take` is arbitrary; results capped by default | NL2KQL: syntax 0.95 but semantic 0.25 with a guide; dropping the schema cut execution 0.58→0.39 |
| **ES\|QL** (Elastic) | `STATS … BY`; explicit `MV_*` reducers | 1,000-row default, 10,000 max; functions on multivalued fields give null plus warning; `LOOKUP JOIN` needs same-name keys | 500 BIRD questions, zero-shot: gpt-5.5 59.0%, opus-4-8 40.4%, sonnet-4-6 30.2% *(vendor)*; no SQL baseline |
| **OpenSearch PPL** | right/full/cross joins gated by a setting (capability gating) | default join inner; subsearch rows capped; engine fallback means semantics differ per query | none found |
| **Splunk SPL / SPL2** | SPL2 accepts SQL-style and pipe syntax in one module | `stats … by f` drops events where `f` is null *(community reports)*; subsearches auto-finalize with an easy-to-miss warning | GPT-4 Turbo 20.4% execution accuracy *(vendor, undated)* |
| **dplyr** | assertions on the join: `relationship = "many-to-one"`, `unmatched = "error"` | default `relationship = NULL` only warns, and only for many-to-many; `na_matches = "na"` matches NA to NA | none specific |
| **Polars** | `validate="m:1"`; `nulls_equal=False` default; `semi`/`anti` | `validate` defaults to `m:m` (no check); join order may vary across runs; API churn leaves stale training data | LLMs "return pandas code or invalid Polars code" (Polars' own guide) |
| **Ibis** | one expression API; `to_sql()` exposes the SQL | frequent removals; per-backend semantics differ | none found |
| **LINQ / EF Core** | `GroupJoin` nests matches per left row so counts cannot fan out; EF Core 3.0 replaced silent client evaluation with an exception | left join needed three constructs until .NET 10; equijoins only | none found |
| **Spark DataFrame** | every transformation has a known `.schema`; name/type errors before execution | `limit` without `orderBy` | 77/77 test-passing runs disagreed with the reference (S6) |
| **MongoDB aggregation** | stages with position-dependent `$match`; `$unwind` has `preserveNullAndEmptyArrays` | `$unwind` drops docs with null/missing/empty arrays, so `$lookup`+`$unwind` is silently an inner join | SM3 [24]: MQL 3.4–21.6% vs SQL 22.6–47.1% zero-shot |

### 3.2 Semantic layers and relationship navigation

| Language | Worth adopting | Trap | LLM evidence |
|---|---|---|---|
| **Malloy** (still "experimental") | declared join cardinality; left outer by default; summing across `join_many` is a compile error that names the fix; `nest:` | bare `avg()` over a joined field only warns; declared primary keys trusted, not verified | one anecdote, no method |
| **LookML** | `relationship:` on joins; symmetric aggregates on by default; fails loudly when fan-out cannot be de-duplicated; `test:`/`assert:` in CI | correctness depends on the dialect and a primary key; median/percentile silently swapped for `_distinct` variants | "up to two thirds fewer errors" *(vendor, no method)* |
| **dbt MetricFlow** (Apache-2.0 since Oct 2025) | entity types (primary/unique/foreign) make join legality a table; rejects fan-out; explain before execution | at most 2 hops; 3 of 11 benchmark questions unanswerable until modeled | 98–100% modeled vs 84–90% text-to-SQL *(vendor, 11 questions)* |
| **Cube** | mandatory `primary_key` and `relationship`; fan and chasm traps detected; one de-dup query per multiplied measure | all joins are LEFT; same cube reached by two paths joined once | none independent |
| **DAX** | measures evaluated in filter context; `COUNTROWS(RELATEDTABLE(Orders))` per-row aggregate over a relationship | `BLANK() = 0` is TRUE; empty-table behaviours; context transition | DAXBench v2: six 2026 models 90–96% with the model supplied; silent-error rate not reported |
| **MDX** (legacy) | hierarchies as navigation *(unverified)* | `NON EMPTY` silently drops rows *(unverified)* | none found |
| **Open Semantic Interchange / Apache Ossie** (spec 0.1.1, incubating Jul 2026) | one YAML model of datasets, relationships, metrics | says nothing on fan-out semantics yet | none |
| **EdgeQL / Gel** (company shut down 2025-12-02; code open) | path expressions and shapes; typed cardinality; no NULL | empty-set propagation silently drops rows | none found |
| **GraphQL** | typed schema with introspection; nested selection as shape | not relational; aggregates are per-server conventions | 85.7% schema-valid vs 58.4% exact match (a 27-point gap) |
| **ORM builders** (Prisma, Django, Drizzle, Hibernate) | per-row relation aggregates (`_count`, Django `Count`); `some/none` as named semi-joins | Django multi-aggregate fan-out (6 and 6 instead of 2 and 3); Prisma `every` is vacuously true for no children | none found |
| **Datomic Pull** | pattern as shape; `:default` per attribute | missing attributes omitted; cardinality-many returns first 1000 values with no marker | none found |
| **Hasura** | relationships in metadata, aggregate field per array relationship | v2 near end of life | none found |

### 3.3 Logic and relational theory

| Language | Worth adopting | Trap | LLM evidence |
|---|---|---|---|
| **Souffle** | static safety: every variable grounded, circular negation rejected | set semantics; arithmetic can make domains infinite | DatalogBench: zero-shot 43–66%, best 75.7%; 27% fail to compile, mostly invented helper predicates; recursion 23–51% vs 68–85% non-recursive |
| **Datomic Datalog** | no NULL; explicit `get-else`, `missing?`; `:with` makes the find basis a bag | `:find` is a set, so SUM/COUNT silently collapse equal values | none found |
| **Logica** (Google, compiles to SQL) | aggregation in the rule head; `distinct` opt-in | recursion unrolled to depth k, "may result in incomplete answers"; non-stratified negation semantics differ | none found |
| **Rel** (RelationalAI) | missing information as absence; first-class `forall`/`exists` (division without the word) | sum over an empty relation is empty, so unpaid orders vanish (fix: `<++ 0`) | about 40% SQL-to-Rel translation, 2024-era models |
| **CozoDB** (stalled) | recursive aggregation limited to semi-lattice ops | set/bag hybrid; termination not provable | none found |
| **DDlog / DBSP / Feldera** | Z-sets (weighted bags) make bag semantics a group | DDlog archived Jul 2026 | none found |
| **TypeQL 3.0** | stage pipeline; 3.15 `None` type replaced implicit optionals | `count` vs `count($v)` differ; argmax via `sort … limit 1` returns one of tied winners | first attempt, no resources: SQL 62.4%, Cypher 58.1%, TypeQL 24.8%; with skill, examples, 4 retries TypeQL 92.3% vs SQL 82.9% *(vendor)* |
| **Tutorial D / Rel DBMS** | no NULL; `MATCHING`/`NOT MATCHING`; `IMAGE_IN` + `IS_EMPTY` instead of division; typed empty-aggregate defaults; `GROUP`/`WRAP` nest instead of fan out | sets only; division by an empty divisor depends on formulation (NOT EXISTS returns all, COUNT-based returns none) | none found |
| **QUEL / QBE** (historical) | aggregates with explicit `by` *(unverified)* | 2-D QBE form not serializable | none |
| **SQL++ / PartiQL** | NULL vs MISSING; `IS VALUED`; `GROUP AS` | permissive mode turns type errors into MISSING | NL2SQL++ first run 32% on mini-BIRD; final accuracy not retrieved |
| **Codd's theorem** | Guagliardo–Libkin: basic SQL with bags and nulls equals relational algebra, and 3VL adds no power | `3 NOT IN {1,2,null}` is unknown, so the query returns empty | none comparing algebra/calculus as targets |

### 3.4 Graph, time series and plan formats

| Item | Worth adopting | Trap | LLM evidence |
|---|---|---|---|
| **Cypher / openCypher** | selector plus quantified path: `ANY SHORTEST (a)-[:L]-+(b)`; default no-repeated-relationship rule | a `WHERE` at MATCH level runs after selection and "can remove all results"; ties under ANY SHORTEST nondeterministic | CypherBench best EX 61.6%; PIPE-Cypher 52% answer mismatch |
| **ISO GQL (39075:2024)** | explicit path modes WALK/TRAIL/ACYCLIC/SIMPLE | engine defaults diverge (Spanner defaults to WALK) | zero-shot GQL and PGQ far below Cypher, few-shot closes most of the gap; "unfamiliarity, not model capacity, is the primary barrier" |
| **SQL/PGQ** (PostgreSQL committed it 2026-03-16 and reverted it from REL_19_STABLE on 2026-09-07; DuckPGQ exists) | `GRAPH_TABLE` returns a table, so it composes with relational operators | cycle behaviour undocumented in DuckPGQ | only inside Text2GQL-Bench |
| **SPARQL** (1.2 still draft) | property paths with set semantics always terminate | fixed-length paths duplicate; unbound FILTER variables silently drop rows *(unverified)* | 75.4% of direct queries hallucinate an IRI; RAG 8.7%; post-generation retrieval about 0% |
| **Gremlin** | `simplePath`, `until`, `times` | `repeat()` has no cycle detection | no standard benchmark |
| **kdb+/q** | `aj` (left time) vs `aj0` (right time); `wj` vs `wj1` prevailing quote explicit | wrong column order gives a wrong result, "not just slow" | pass@1 59%; sparse training data blamed |
| **PromQL** | `@` pinning, subqueries, `anchored`/`smoothed` modifiers | implicit 5-minute lookback silently makes series vanish | plain prompting: 86% syntax, 28% metric-name, 2.6% full-query accuracy |
| **Flux** (maintenance mode) / **InfluxQL** | gap-fill as a clause *(unverified)* | Flux is a dead end | none found |
| **TimescaleDB hyperfunctions** | `last(v, ts)` is latest-per-group with an explicit order column; `time_bucket_gapfill`, `locf` | experimental API tier may change | none found |
| **ASOF JOIN** (DuckDB, ClickHouse, Snowflake) | Snowflake separates `MATCH_CONDITION` from keys | DuckDB inner unless `ASOF LEFT`; Snowflake tie-break nondeterministic; ClickHouse unmatched rows get type defaults | no as-of-specific benchmark |
| **Substrait** (v0.110, 0.x) | Semi, Anti, Single and Mark join types | no recursion, no ASOF, no null-aware anti-join flag | none |
| **Apache Calcite** | RelBuilder anti join; `AsofJoin`; `LogicalRepeatUnion` | RelToSql keeps shipping wrong SQL | none |
| **SQLGlot** | `unsupported_level=RAISE` turns best-effort into an error | default is warn and translate; "not a validator" | LLM dialect translation 56.3% vs SQLGlot 35.2% |
| **DataFusion plan / Ibis IR** | `RecursiveQuery`, semi/anti/mark joins; explicit `semi_join`, `asof_join(tolerance)` | tied to one engine; Ibis asof bug (S11) | BIRD-Python reaches parity with SQL once context gaps close |

### 3.5 Balances, units and calendars

Read for `column_facts.md`. We ran none of these products.

**A balance adds up over accounts and not over time.** Tools call such a measure *semi-additive*.

| System | How it is declared | A missing last row | Source |
|---|---|---|---|
| **XBRL 2.1** (company filings) | every item has `periodType` `instant` or `duration`; monetary items may state a debit or credit side | not applicable | specification |
| **Snowflake** semantic views | `NON ADDITIVE BY (year, month, day)` on the metric | dropped. The documentation's example: the checking account has no row on the last day of 2024 with data, so the customer's balance is the savings account's 210 | documentation |
| **dbt MetricFlow** | `non_additive_dimension` with `window_choice: min` or `max` | dropped by default; `window_groupings` keeps each entity's own last row | settings from the documentation, behaviour from a secondary article |
| **Databricks** metric views | `semiadditive: last` or `first` | dropped in the documented pattern | secondary article |
| **Analysis Services** cubes | `LastChild`, `LastNonEmpty` and others | the choice is in the function's name | secondary article |
| **Apache Ossie** (open interchange format) | nothing in the draft yet; under discussion since November 2026 | | secondary article |

- **Both answers can be right.** In the article's example, three days of subscription revenue for four customers,
  the total on the last day is 370, each customer's last value adds up to 450, and adding every row gives 1,100. A
  cancelled subscription should drop out; a warehouse that did not report should not. *Effect:* `missing` is a
  required argument (P5).
- **The fact gets lost between tools.** A dbt-to-Ossie converter dropped the setting and exported a plain `SUM`,
  with no error (reported 24 November 2026, fixed 1 December). One reported case: monthly recurring revenue of 24,200
  came out as 695,900. *Effect:* the fact belongs to the column, not to one metric, and follows its value.
- **The rule protects the metric only.** In all of these a query on the underlying table can still add the balances
  up. *Effect:* Pipette checks every program, whether or not it uses a definition.

### 3.6 Accounting systems

**Drafts: posted only, with a switch.**

| System | Convention | Source |
|---|---|---|
| **Odoo 19** | reports have an entries filter whose default is "Posted Entries Only"; drafts can be included | documentation |
| **NetSuite** | journal entries are not posted until they are approved | documentation |
| **SAP** | parked documents are not in account balances; line-item reports can show them *(unverified)* | community forum, from a search result |
| **ERPNext** | the ledger report leaves cancelled entries out unless `show_cancelled_entries` is set | source code |
| **Oracle Fusion** | one balance table holds actual, budget and encumbrance rows, told apart by `ACTUAL_FLAG` | documentation |

*Effect:* a column that must be stated may have a default, which a person declares and the answer shows. Closing
entries get none: ERPNext's financial statements have an option to leave them out, because it depends on the
statement.

**What they are written in, and how they read the ledger.**

| System | Main language | Ledger queries |
|---|---|---|
| **Odoo** | Python | SQL on PostgreSQL, partly generated |
| **ERPNext** | Python | hand-written SQL and a query builder |
| **SAP S/4HANA** | ABAP | ABAP SQL and database views, pushing work to the database |
| **GnuCash** | C, C++ and Scheme | not read |
| **Beancount** | Python | its own SQL-like tool, `beanquery` |
| **hledger** | Haskell | not read |

SQL does the reading, and application code does the posting, approvals and tax. *Effect:* accounting is an optional
add-on for questions about the books, not part of the core and not a replacement for the application.

**BookSQL** (NAACL 2024): 100,000 question and SQL pairs over the books of 27 businesses, from 183 seed questions.
Its schema has no currency, fiscal period, draft status or account hierarchy, and the data is
licensed for non-commercial use only (CC BY-NC-SA 4.0).

**EntSQL** (2026): 1,066 questions from the question-and-answer logs of a large company, over 15 areas of finance, treasury, management,
HR and union work, each with a long document that holds the business rules. The paper's best system gets 15.9% right with
those documents. Databases and questions are public (CC BY 4.0); the reference answers are not. *Effect:* the main source
of questions for our pilot (`column_facts.md` §4).

## 4. Catalog of silent defaults

Each row is a default that silently changes an answer. The last column is how Pipette avoids it.

| Where | The default | Effect | Pipette counter |
|---|---|---|---|
| KQL `join` | `innerunique` | inner join with left-side dedup | `join` is a plain inner pairing; dedup is a separate, named `distinct` |
| PPL | default join inner; subsearch rows capped; duplicate columns overwritten | rows vanish, no notice | `how` is always visible; caps are reported (§8.4); duplicate names are an error |
| ES\|QL | 1,000-row default result cap | truncated results | any cap is reported with `truncated` and totals |
| ES\|QL `LOOKUP JOIN` | same-name join keys | wrong key chosen | `join` states the relationship or `on` |
| Splunk `stats … by f` | drops events with null `f` | rows vanish | N1: a nullable group key needs a stated policy |
| dplyr `join` | `relationship = NULL` warns only for many-to-many; `na_matches = "na"` | silent fan-out; NA matches NA | `on` joins state or infer cardinality; mismatch is an error |
| Polars `join` | `validate = "m:m"`; order may vary | no check; unstable order | same; order is a tracked property |
| MongoDB `$unwind` | drops null, missing, empty arrays | `$lookup`+`$unwind` becomes an inner join | `apply`/`join` with explicit `keep_left` |
| DuckDB `ANTI JOIN` | ignores right-side NULLs | differs from `NOT IN` | `lacks` is `NOT EXISTS`; `not in` over nullable values needs a policy |
| DuckDB `GROUP BY ALL` | group keys follow the select list | grain changes when you edit the list | `group` names its keys |
| DuckDB `POSITIONAL JOIN` | pairs by physical order | nondeterministic | not offered |
| Django | multiple `Count` annotations over joins | 6 and 6 instead of 2 and 3 | each relation aggregate is evaluated in isolation (§5.6) |
| Prisma `every` | true when there are no children | vacuous truth | `has_all` requires `if_empty` |
| EdgeQL | empty set propagates through operators | `filter` quietly drops rows | N1; no implicit empty propagation |
| DAX | `BLANK() = 0` is TRUE | wrong equality | `=` on nullable needs a policy |
| Datomic `:find` | results are sets | SUM/COUNT collapse equal values | bag semantics; `distinct` explicit |
| Datomic Pull | cardinality-many returns first 1000 | truncation with no marker | no silent caps |
| Rel `sum` of an empty relation | empty, not 0 | unpaid orders vanish | `sum(x) ?? 0` required; `count` is 0 |
| PartiQL permissive mode | type errors become MISSING | errors hidden | strict only |
| Cypher | `WHERE` at MATCH level runs after selection | can remove all results | path patterns name a mode and filter before selection |
| GQL / Cypher `ANY SHORTEST` | picks any one of the ties | nondeterministic | tie policy required |
| PromQL | 5-minute lookback and staleness | series vanish | time windows explicit |
| ClickHouse ASOF | unmatched rows get type defaults | silent zeros | `as_of` states null-fill |
| Snowflake ASOF | nondeterministic tie-break | unstable | `as_of` requires a tie-break |
| Logica recursion | unrolled to depth k | incomplete answers | `fixpoint` raises at its cap |
| LookML | median/percentile silently swapped for `_distinct` | different statistic | no silent substitution |
| Cube | same cube reached by two paths joined once | wrong results | paths named; ambiguity is an error |

## 5. Evidence by hypothesis

| Hypothesis from the design | Verdict | Notes |
|---|---|---|
| H1 Most failures are semantic or grounding, not syntax | **Supported** (competent models); mixed for unfamiliar dialects and small models | taxonomies disagree; 39.9% of errors in one study were "unclassifiable" |
| H2 Silent wrong answers are a large share of surviving errors | **Supported** that most errors are silent; mixed on which classes dominate | fan-out is the only silent class with a number. **BIRD-FanOut:** grain-aware hints cut fan-out errors from 18.4% to about 13% of runs, but overall accuracy moved less, "because most remaining errors are not fan-out". No quantitative study of NULL, tie or outer-join-count bugs found |
| H3 An IR simpler than SQL helps | **Old-model support only** | NatSQL +1.1 to +6.3 EM, QPL +7.4 on medium; both on fine-tuned models; no head-to-head with GPT-4o-class prompting |
| H4 Constrained decoding removes invented names | **Mixed** | helps small models; little headroom for frontier (S2) |
| H5 Structured diagnostics beat raw error text | **Mixed; no controlled raw-vs-structured test** | error text reaches only the loud minority; untargeted LLM repair repaired 10.9–23.3% but introduced 5.3–40.1% new errors, while rule-based execution checking had 95.9% precision |
| H6 FROM-first syntax is easier | **No accuracy evidence; one negative test** | S1 |
| H7 A semantic layer improves accuracy | **Supported**, largest effect found, vendor bias | S9; oracle function docs added only 0.17 point on Spider 2.0 |
| H8 Low-resource languages lose accuracy unless given grammar and examples | **Supported for 2024–25 models**; for 2026 models the loss moved from syntax to dialect semantics | no same-question SQL-vs-new-language comparison on 2026 frontier models exists |
| H9 Rare symbols cost more tokens | **Supported** for per-symbol cost; no accuracy evidence | S5 |

## 6. What nobody has measured

These are the gaps our evaluation (design doc §11) has to fill itself:

1. A same-question comparison of SQL against a new relational language on 2026 frontier models,
   with a closed error set and silent errors counted.
2. Retrieval of macros or definitions **by natural-language description** (every positive result
   supplies definitions wholesale in the prompt).
3. Per-class silent-error rates for NULL handling, ties, outer-join counts and empty-set division.
4. Raw versus structured error feedback, with everything else held fixed.
5. Whether named relationships reduce join-key errors (ES|QL's same-name keys were its top
   failure class; the converse is untested).
6. Accuracy effect of pipe syntax on frontier models (S1 covers only open models with long docs).

## 7. Maintenance and ecosystem risk

Borrow concepts, not syntax or dependencies. Gel Data shut down (2025-12-02); DDlog archived
(Jul 2026); Flux in maintenance mode; Cozo stalled; PRQL's development slowed (README, Jul 2026);
Malloy still "experimental"; MDX legacy; Hasura v2 nearing end of life; PostgreSQL 19 reverted
SQL/PGQ; SPARQL 1.2 still a draft; openCypher folded into GQL. Alive and relevant: Souffle,
Datomic, TypeDB, RelationalAI Rel, PartiQL, SQL++, MetricFlow, and the Apache Ossie (Open
Semantic Interchange) effort.

## 8. Sources

Primary sources are linked in the research passes' reports; the ones most relied on:

- Pipe syntax: https://research.google/pubs/sql-has-problems-we-can-fix-them-pipe-syntax-in-sql/ ;
  Snowflake evaluation https://arxiv.org/html/2503.24364v1
- LLM error studies: https://arxiv.org/html/2501.09310v1 ; https://arxiv.org/html/2603.03742v1 ;
  https://arxiv.org/abs/2411.07763 ; https://arxiv.org/abs/2611.29009 (BIRD-FanOut)
- ES|QL benchmark: https://www.elastic.co/search-labs/blog/text-to-esql-benchmark
- Semantic layer: https://arxiv.org/abs/2604.25149 ;
  https://docs.getdbt.com/blog/semantic-layer-vs-text-to-sql-2026
- Gold-label audit: https://arxiv.org/html/2601.08778v3
- Low-resource languages: https://arxiv.org/html/2411.05521v2 ; https://arxiv.org/html/2404.02933v2 ;
  https://arxiv.org/abs/2609.37233 ; https://typedb.com/blog/benchmarking-llm-query-generation-across-sql-cypher-and-typeql
- Constrained decoding: https://arxiv.org/abs/2607.11951 ; value retrieval https://arxiv.org/pdf/2604.09470
- Nulls and algebra: https://www.doi.org/10.14778/3151113.3151116 (Guagliardo–Libkin) ;
  https://typedb.com/blog/replacing-implicit-optionals-with-a-none-type-in-typedb
- Join assertions: https://dplyr.tidyverse.org/reference/mutate-joins.html ;
  https://docs.pola.rs/api/python/stable/reference/dataframe/api/polars.DataFrame.join.html
- Fan-out in BI layers: https://docs.malloydata.dev/documentation/language/aggregates ;
  https://docs.getdbt.com/docs/build/join-logic ; https://docs.cube.dev/reference/data-modeling/joins
- As-of: https://code.kx.com/q/ref/aj/ ; https://docs.snowflake.com/en/sql-reference/constructs/asof-join
- Plan IRs: https://substrait.io/relations/logical_relations/ ; https://calcite.apache.org/docs/history.html
- Balances (§3.5): https://www.xbrl.org/Specification/XBRL-2.1/REC-2003-12-31/XBRL-2.1-REC-2003-12-31+corrected-errata-2013-02-20.html
  (§5.1.1.1) ; https://docs.snowflake.com/en/user-guide/views-semantic/sql ; https://docs.getdbt.com/docs/build/measures ;
  secondary: https://datalakehousehub.com/blog/semi-additive-measures-semantic-model-portability/
- Accounting systems (§3.6): https://www.odoo.com/documentation/19.0/applications/finance/accounting/reporting.html ;
  https://www.odoo.com/documentation/19.0/applications/finance/accounting/reporting/year_end.html ;
  https://github.com/odoo/odoo/tree/19.0/addons/account/models ;
  https://github.com/frappe/erpnext/tree/develop/erpnext/accounts/report ;
  https://docs.oracle.com/en/cloud/saas/netsuite/ns-online-help/section_163164516146.html ;
  https://docs.oracle.com/en/cloud/saas/financials/25d/oedmf/glbalances-25110.html ;
  https://archive.sap.com/discussions/thread/3279706 (search result only) ;
  https://github.com/beancount/beanquery ; https://arxiv.org/abs/2406.07860 and
  https://huggingface.co/datasets/Exploration-Lab/BookSQL (BookSQL) ;
  https://arxiv.org/abs/2606.03363 and https://huggingface.co/datasets/XuWave/Rethinking_Enterprise_Text_to_SQL (EntSQL) ;
  https://github.com/xlang-ai/Spider2 ; https://github.com/glee4810/EHRSQL
