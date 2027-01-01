# Pipette

Pipette is a pipeline query language for AI agents to write instead of SQL. It compiles
to PostgreSQL SQL, and it checks a program against the catalog and, when run, against
the data: a join that multiplies rows, a tie that decides which rows a `take` keeps, a
null that changes an answer, a text literal in the wrong letter case. Those are the
errors that make an agent's SQL return a plausible wrong answer without any error.

- `docs/design/pipette.md`: the design. `docs/design/pipette_survey.md`: the survey of
  query languages behind it. `docs/design/pipette_small_model.md`: training small models.
- `eval/`: the evaluation harness (frontier models, BIRD, LiveSQLBench, small-model
  training). Benchmark data is not included; see `eval/README.md`.
- `paper/`: the technical report (draft).

Licensed under either of MIT or Apache-2.0, at your option.

This crate (`pipette-ql`, library `pipette`, command `pipette`) is the implementation: a
parser, a checker, a translator to PostgreSQL SQL, and a runner.

```
orders
| filter placed_at in last(90d) and status = 'shipped'
| join customer
| group customer.region : revenue = sum(total), n = count()
| take 5 by revenue desc ties: keep
```

```
pipette --catalog examples/shop.json program.pipette        # JSON: sql, columns, probes, diagnostics
pipette --catalog examples/shop.json --sql < program.pipette
```

Library: `pipette::compile(text, &catalog, &Options::default())`.

### Running a program

```
pipette run --conn "host=127.0.0.1 port=5432 user=postgres dbname=shop" program.pipette
pipette catalog --conn "..." > catalog.json      # the server's schema as a catalog file
pipette catalog --conn "..." --merge catalog.json > enriched.json   # add json structure to a file
```

`run` translates the program, then, inside one read-only snapshot, runs its probes and
its SQL on a PostgreSQL-compatible server. It prints JSON with a `status`:

| Status | Meaning |
|---|---|
| `ok` | `rows` (the first `--max-rows`, default 200; `row_count` is the total) and `observations`: each stated policy that changed something on this data, with its row count, and what the data says about an answer that looks like nothing matched (below) |
| `failed` | a check failed on the data, for example nulls reached an operand with no policy. `failures` gives the count and the fixes; no rows are returned and the program's SQL is not run |
| `rejected` | the program has an error; nothing was executed |
| `error` | the server refused a statement |

A probe that only reports (`observe`) and that the server refuses or cancels (a
`statement_timeout`) is skipped inside a savepoint: the answer is returned with a
`probe_skipped` observation saying which count is missing. A probe that can fail the
answer still stops the run with `error`.

**An answer that looks like nothing matched.** When the answer has no rows, is one row of
nulls (`null_answer`) or of zeros and nulls (`zero_answer`, what a count or a sum over no rows
gives), has a column null in every row (`null_column`), or has several rows and a numeric column
that is 0 or null in every one (`zero_column`: each row's own count or sum found nothing), `run`
says so in an observation (`empty_answer` for no rows) and then, in the same snapshot, runs the program's `explain`
probes, which read only the tables (for SQL, see *SQL checks*): for each text literal compared with `=` or `in`, whether
any row of its column holds it (`value_absent`: "no row of 'circuits' has location =
'Melbourne'"), and for each comparison of a column with a literal by `<`, `<=`, `>`, `>=` or
`between` in a filter's `and` chain, the column's range and how many rows the comparison alone
keeps (`value_range`: "transactions_1k.date holds values from 2012-08-23 to 2012-08-26"). They
only report. Separately, for every such text literal, a `value_elsewhere` observation (run with
the other probes, whatever the answer) says, when no row of the column holds it, which values of
the same column contain it or are contained in it, and which other text columns hold it
(ignoring case and surrounding spaces): the table's own, those of the tables one relationship
away, and columns of the same name anywhere, at most 20, and listed values. An agent's host can
treat these as the empty-result case: the evaluation harness asks the model once whether such an
answer is right, with the notes.

Without `--catalog`, `run` reads the tables, keys and foreign keys of one schema
(`--schema`, default `public`) from the server, and selects that schema for the
snapshot, so the tables queried are the ones the catalog describes. What it reads:

- Keys and foreign keys come from `pg_constraint` (a role that can only `SELECT` sees
  them there), or from `information_schema` on a server without it.
  There a foreign-key name used on two tables cannot be attributed and is left out.
- A foreign key to another schema is left out, and so are the keys of an inheritance
  parent, which its children's rows do not obey.
- Each column's type is the one PostgreSQL reports (`timestamp with time zone`, `real`),
  and a text column whose collation is nondeterministic (an ICU collation declared
  `deterministic = false`, under which texts that differ can be equal) is marked
  `"deterministic": false`: `where_never_true` reads a literal only as the server
  compares it.
- A text column with few distinct values over many rows gets its values listed
  (`--values N`, default 20), so a mistyped literal is caught. `char(n)`, `uuid` and
  `citext` columns get none. The list is every distinct value at the time it is read,
  whatever N is; in a saved catalog file it is a snapshot, and a value inserted later is
  rejected as unknown until the file is refreshed. It is only a warning where other rows
  come through without it: beside a listed value (`status in ('paid', 'done')` with no
  'paid' row yet, or two parts of an `or` on that column), beside `is null` if the column
  may be null, and for `status != ''`. It stays an error if a listed value is spelled much
  like it, or if what does not match is in the answer: under `not`, in `not in` and
  `lacks(...)`, in a `case` or a shown test (`derive paid = has(...)`), on the side
  of a join whose missing matches are kept (the right of `keep_left`, what comes before
  `keep_right`), in the order a `take` picks by, in `bool_and`, and in an aggregate that a filter compares, unless that is a bare
  `count` or `max` on the greater side (`count(... where ...) > 1`): `count(...) = 0`,
  `count(...) < 3`, `min(...) > 5` and `count(orders) - count(... where ...) > 0` may pass
  because of what was not found. (A value given a name first and tested later, as in
  `derive n = count(... where ...) | filter n = 0`, is not followed: that is the warning; the rows of a `let` are: `lacks(paid | ...)` checks the filters
  in `let paid = ...`.) The error's fix compares without the
  list, naming the value and the comparison as the program wrote them
  (`cast(customer.status as text) = 'returned'`, `!=`, the whole list of an `in` or
  `not in`): a cast is not checked against the list,
  though the data is still asked whether the literal is a misspelling of a stored value
  (`value_spelling`). A literal that is a listed value in another letter case or with
  spaces around it is offered that value instead (`'east'` → `'East'`).
- A json or jsonb column gets its structure (`json` on the column): from at most
  `--json-rows N` of its non-null values (default 2000; 0: none), every key path below
  the top-level object with the JSON types seen there (`number`, `string`, `boolean`,
  `object`, `array`) and whether a JSON null or a missing key occurs. Arrays are a type
  and are not entered. The rows are a random sample spread over the whole table and its
  partitions (`TABLESAMPLE BERNOULLI ... REPEATABLE`, then a fixed pseudo-random order, so
  the same data gives the same file), not the first ones stored, so a shape that changed
  over time shows up. This too is a sample: a key only unsampled rows hold is unknown. A
  sample cut off (keys more than 8 levels down, more than 200,000 nodes, or more than 2000
  distinct paths, as when keys are data such as dates) records `listed_depth`, the levels
  it lists whole (keys are walked a level at a time). A key at such a level is checked as
  usual (and nothing is read below a listed key whose values were never objects); one
  below them that the sample does not list is read as written, untyped, with an
  observation that it is unchecked. Keys that skip levels in a cut-off sample are not
  completed (the error offers what is listed). Each column's query may take 5 s and the
  whole sampling 60 s (a column's queries share what is left of it); a spread sample that
  takes too long is replaced by the first rows stored, and a column not read in time gets
  no structure, each with a note on stderr. The sample is drawn for non-null values, using
  the planner's null fraction.
  Only `pipette catalog` samples; `run` and `describe` without `--catalog` do with
  `--json-rows N`.
- A json key path whose sampled values are all strings gets its values listed
  (`values` on the path) the way a text column does: read from the whole table, not
  the sample, when it holds at most `--values N` distinct strings and at most half as
  many as the values that hold one there. One query per json column (at most 64 such
  paths each), under the same limits as the sampling (5 s a column, 60 s in all); a
  column whose query does not finish gets no lists, with a note, since a partial list
  would refuse correct literals.
  `pipette catalog --conn ... --merge <file>` prints `<file>` refreshed from the server,
  tables and columns matched by name, and everything else kept, so a catalog with
  descriptions can be enriched: the structure put into its json columns, a column's
  `"deterministic": false` written (or removed) as its collation now is, and its type
  replaced where the server's reads otherwise (a `timestamp without time zone` that is now
  `timestamp with time zone`, a `numeric` now `real`; `int` for `integer` is kept). What it
  changes or cannot match goes to stderr. A catalog without structure reads as before.
- The catalog gets the session's time zone (`"time_zone": "America/Los_Angeles"`), the zone
  programs read times in today. `--merge` adds it to a file that has none and keeps a file's own.
  See *Time zones* below.

Limits: the catalog is read just before the snapshot opens, not inside it; `--max-rows`
limits what is printed, not what the server sends. Library:
`pipette::run(&mut db, text, &catalog, &RunOptions::default())`, where `db`
implements `Database` (`pg::PgDatabase` for a server). The `runner` feature (on by
default) holds the server client; without it the crate depends only on serde.

### Checking the answer against the question

The checks find what is wrong with a query whatever was asked: a join that repeats amounts, a value no row has.
They cannot know that the question said "resellers only" and the query does not. The model that wrote the query
can, so `pipette run --review` adds the request to a good answer, for Pipette programs and with `--lang sql`:

```json
{ "status": "ok", "rows": [ ... ], "review": { "text": "Your query runs. Before its answer is used, check it against the question. ..." } }
```

Pipette calls no model. The host (the script or application that calls Pipette and the model) sends `review.text` in the
same conversation, where the model still has the question, the schema and the definitions. For SQL the text asks the model to list every requirement
of the question and name the part of the query that meets each one; for a Pipette program it only asks to read both once more and say whether the program is
right. Both end with NO CHANGE or with a corrected query, and hold the first 8 rows of the answer, each cell cut at 60 characters.

**How well it works.** With Qwen4-35B (thinking on) writing SQL, on 292 questions nobody working on Pipette had read, asked
twice each: silently wrong answers fell from 131 to 87 of 584, and right ones rose from 451 to 494. On 158 practice questions
the gain was smaller: from 76 to 60 of 316. That is Pipette's
checks and this step together; the checks alone account for a handful. The 292 questions were on one database, and each stated every condition.
The runs used `--observe-nulls --probe-timeout-ms 30000`; without `--observe-nulls` more answers and more corrected queries are withheld. It takes two to three minutes and 3,000 to 4,000 tokens an answer on that model, so it is off
unless asked for. A plain "is the query right?" is close to the list: it left 55 silent errors against 60 on the practice questions, and 97
against 87 on the 292 unread ones, where it took 135 seconds a reply instead of 155. So for SQL `--review` keeps the list.

**For Pipette programs** `--review` sends that plain text, tested on the practice questions only: silent errors fell from 86 to 60 of 316 and right answers rose
from 226 to 252, both counted after Pipette's own checks. About a third of those 60 differ from the reference only in a label or in the order of rows. Without these it is
39 for Pipette and 25 for SQL with the same text (p = 0.03, counted afterwards), so on these practice questions Pipette leaves more real errors than SQL. A run
with the newest version left 37, and 1 failed answer instead of 4, which may be chance; half of these 38 leave out one condition of the question, most often a location. It takes about 2 minutes and 2,800 tokens an answer.

**If a program or query leaves a choice unsaid** that the catalog marks (`choices`, below), the text says what the answer covers: "place: both the distribution
center and the showroom". In tests on the practice answers that got this note, real errors (wrong in content or failed) fell from 19 to 2 of 77 for Pipette programs, with no good answer spoiled, and from 13 to 3 of 59 for SQL, with one spoiled. The two choices were
marked after reading the errors on these same questions. On 77 new questions about the same database (one run) there was no clear gain: 21 real errors fell to 17 among the 64 answers with a note, both languages together, where the rule asked for a fall of a third. Only 6 of those 21 left out
a marked choice; the note got it added in 5, and 3 became right. So mark a choice when you see it go wrong in your own questions, and do not expect more from the note than that. The second look itself held on the new questions: 17 answers mended, none spoiled.

**Not tested yet:** other models, short questions, and agents. An agent that calls
Pipette as a tool should not be given this text as it is: it asks for a reply that ends in NO CHANGE or in a query,
and the agent might show just that to the person. Details: `docs/design/coverage_step.md`.

**What the host does**

1. If the answer has a note that nothing matched (`empty_answer`, `null_answer`, `zero_answer`, `null_column`,
   `zero_column`, `value_elsewhere`), send that first, once, with the `value_absent` and `value_range` notes that say why. The test's words:

   > Your query ran and returned no rows. If a value in a filter may be spelled differently in the data, or a condition or join
   > may match nothing, reply with a corrected query. If that result is the correct answer, reply with the same query again.
   >
   > What the data says:
   > - no row of 'account' has name = 'Clearwater'

   Run the query that comes back. Its answer is the first answer below.
2. Send that answer's `review.text`, and act on the reply by the first line of this table that fits. One round, not a loop.

| The reply | Then |
|---|---|
| was cut off by a length limit | the first answer stands, and the check did not finish |
| has a line that says only NO CHANGE, inside or outside a code block (`*`, backticks and a full stop do not count) | the first answer stands |
| has a code block | the last one is the new query: run it with all checks. A good answer becomes the answer. If it is refused, the model may mend it once; if that is refused too, or the second reply has no query, the first answer stands and the correction failed |
| anything else | the first answer stands, and the check did not finish |

**If the new query returns another number of columns** than the first answer, ask once more before it replaces it: it may only look
something up. The words of the test:

> This program returns 6 columns (subscription_id, customer_id, status, ...). The answer it would replace returns 1 column (last_export).
>
> The program you send becomes the answer to the question. If this one is that answer, send it again. If it only looks something up, send
> the whole corrected program instead, or end with the single line NO CHANGE to keep the first answer.

Handle this reply by the same table; what it sends is not asked about again. (Four cases, all from Pipette programs: two right answers were kept that a
lookup had replaced, and the one real correction stood. A lookup with as many columns as the answer, seen once in SQL, still gets through.)

A new query does not replace the first answer if it returns no rows, or one row of nulls, where the first had more; nor if it is
a `fork`, or `readings` that differ or did not all run. Then too the correction failed.

3. Tell the person what happened, by the rows and not by what the model says it did:

| | |
|---|---|
| Not changed, or the same `rows` in the same order and the same `row_count` | nothing |
| Other rows | the new answer, with "Changed after a check against the question", and the first one where the person can see it. Not "corrected": about 4 in 10 such changes did not mend a wrong answer |
| The correction failed | the first answer, with "A check questioned this answer, but the corrected query gave no usable one" |
| The check did not finish | the first answer, with a note that the check did not finish |

Where `truncated` is true, a difference after the rows returned does not show; a higher `--max-rows` does.

Never "verified": about 1 in 8 of the answers the model left alone was still wrong. (This and the 4 in 10 are for SQL
with the list, over both sets of questions. For Pipette programs with the plain text it was about 1 in 6, and 1 in 4.)

**Options and limits**

- `--review-rows N` sets how many rows the text shows. With 0 it gives only their number and the column names. That alone does not
  keep data from a model: the result still has `rows`, and notes may quote stored values, so a host with that need sends only
  `review.text`, and leaves out or edits the notes of step 1 and the messages of a refused query. Other numbers than 8 have not been tested. A `--max-rows` below it leaves fewer rows to show.
- **Cells are data.** A text stored in a table may read like an instruction to the model that gets it.
- There is no `review` for an answer that is `failed`, `rejected` or in `error` (the model has something to mend already), nor
  for `fork` and `readings`.
- Library: `pipette::review_text(&out, sql, rows)`, with `REVIEW_ROWS` for the 8.

### Comparing two answers to one question

Ask a model the same question twice, separately, and compare: where the two answers differ, one of them is usually wrong. **For SQL this is recommended,** in these steps:

1. Ask twice, in two conversations that do not see each other, at the sampling settings the model's makers recommend. At temperature 0 a second attempt is nearly a copy.
2. Compare the two results with `pipette compare`.
3. **The same:** give the first answer its second look (above) and show it.
4. **They differ:** give both their second look and compare again. If they still differ, show both with the warning in `text`, and let the person choose.

In a test on 146 questions nobody working on Pipette had read (Qwen4-35B, two runs), 12.1% of the answers after a second look were wrong in content without a word. With these steps it was 4.8% of the answers without a warning, and 5.9% of the right answers got one.
It costs about 60% more model time than one answer with its look, and the typical wait grew from 175 to 210 seconds on our machine. An answer without a warning is not proven right: about 1 in 20 was still wrong, so do not call it "verified". For Pipette programs this is not tested yet. Details: `docs/design/two_answers.md`.

The command works for any two answers, in SQL or Pipette:

```
pipette compare first.json second.json
```

It reads two outputs of `pipette run` and runs nothing:

```json
{ "verdict": "differ", "rows": [10, 10], "same_columns": ["shop", "orders"],
  "differ_columns": [ { "first": "discount_share", "second": "discount_pct", "rows": 10,
      "examples": [ { "row": ["Northside Books", "14"], "first": "12.4", "second": "11.8" } ] } ],
  "text": "The question was answered twice, separately, and the two answers differ. ..." }
```

- `same`: the same rows. The order of rows and of columns, and the names of columns, do not count. Numbers in two columns match to the decimals of the column that shows fewer (11.8 and 11.83), or within one part in a million.
  Whole numbers are not taken as rounded: 12 is 12.00, but not 11.83,
  and where both columns hold only whole numbers they must be equal. An empty cell and 0 match, and so do a day and its midnight, a month and its first day, `t` and `yes`, and text in another case or with other spaces.
  A time zone counts only if both show one. Units are text: `12.4%` is not 12.4, and `$5` is not 5.
  Since names do not count, two answers that hold the same values under exchanged names (`revenue` and `cost`) are `same`: check the names if you show both.
- `differ`: which columns hold other values, and in which rows, where the shared columns identify a row. Otherwise how many rows only one of them has (`only_first`, `only_second`), with up to 5 of each.
  `text` is a request to the model that has the question: say in plain words what each answer takes into account, and ask the person which was meant. Its wording has not been tested.
- `not_compared`: as many rows in both, but not all of them are in the files (raise `--max-rows`), or too much to compare in about a second.

An answer that is not `ok`, a `fork`, and `readings` that differ are refused.

**Before the second query runs,** for a database where a query is expensive:

```
pipette compare --queries first.sql second.sql
```

Each file is SQL, or an output of `pipette compile` or `run`, whose `sql` is taken. `same_query` means the same text apart from spaces, comments and the case of names and keywords, so running the second tells nothing new.
Anything else is `unknown`, not "different". Models seldom write the same text twice: of 128 pairs of practice queries that gave the same rows, 5 were the same text. **The same `EXPLAIN` output does not mean the same query:**
PostgreSQL shows one plan for `LIMIT 5` and `LIMIT 10`, and for `SELECT name ... ORDER BY total` with and without `total` as a column.

**Where it is `unknown`,** both queries can run on a small copy of the database (`pipette run --conn <copy>`, then `compare`). If they differ there, they are not the same query. If both return nothing there, it says nothing.

Library: `pipette::compare(&Answer, &Answer)`, with `Answer::from(&RunOutput)` or `Answer::from_json`, and `pipette::same_query(&str, &str)`.

## The language in this version

A program is optional `let name = pipeline` bindings, then a pipeline. A pipeline is a
source (a table, a binding, or a parenthesized pipeline; `as alias` names it) followed
by stages after `|`. `--` starts a comment.

| Stage | Form |
|---|---|
| `filter` | `filter <condition>`. After a `group` it filters groups (SQL's `HAVING`). |
| `derive` | `derive name = <expr>, ...` adds columns. |
| `keep` | `keep a, b as c, d = a * 2` projects: `name = expression` names a value, as in `derive` (`keep a = 5 as is_five` is the comparison). A constant under the name of a column (`keep id, status = 'paid'`) is refused (`keep_constant`): it reads like the test. `keep except a, b` drops. |
| `group` | `group <keys> : name = <aggregate>, ...`. Keys may be `name = <expr>`. No keys: one row. |
| `join` | `join [pair\|keep_left\|keep_right\|keep_both] <relationship>`, or `join ... (<pipeline>) via <relationship>`, or `join ... <source> on <condition> [expect <cardinality>]`. |
| `sort` | `sort a desc, b nulls: last`. Must be directly before `take`, or last (only `keep` may follow it, so a sort key need not be returned). Before a `take ... by ...`, which states its own order, a sort is redundant and ignored. Directly after a `keep`, a sort (or `take ... by`) may name a column the keep dropped, as SQL's `ORDER BY` can (`keep text \| sort date desc`); it is not returned. |
| `take` | `take n by <keys> ties: keep \| break(<cols>) \| error`, `sort ... \| take n ...`, or `take any n`. A tie-break column may say `desc` (`break(order_id desc)`). With no `ties:`, the answer is withheld only where rows really tie at the cut and which of them are taken could show (*Ties*, below). Where the program's own pipeline (not a `let` or a source in parentheses) ends in a `take n by` or a `sort \| take n` that only `keep`, `derive`, `filter` or `join` follow, the rows are returned in the order of that `take`, rows a `keep_right` or `keep_both` adds last. A `sort` after it states another order; `take any`, `group` and `distinct` leave none. |
| `expect` | `expect unique(<cols>)`, `expect not_empty`. |
| `distinct` | One row per distinct combination of the current columns (`keep a, b \| distinct`). A null counts as one value. |

Expressions: `and or not`, `= != < <= > >=`, `same` (null-safe equality), `is [not] null`,
`[not] in (...)`, `[not] like` / `ilike`, `in last(90d)`, `cast(x as int|num|text|date|timestamp|time|bool)`
(also written `x::int`), `+ - * / %`, `a ^ b` (power), `x ?? default`, `case when .. then .. else ..`,
`div(a, b)`, `extract(year from x)` (as `date_part('year', x)`),
functions (`lower upper length char_length trim ltrim rtrim btrim lpad rpad initcap replace
translate regexp_replace substr substring split_part left right strpos concat concat_ws abs round
trunc floor ceil sign mod power pow sqrt ln exp log log10 date_trunc date_part to_char to_date
to_number make_date date age now coalesce nullif greatest least`), PostgreSQL's meaning in each.
`round(x, n)` and `trunc(x, n)` compute in `numeric`, since PostgreSQL has no
`round(double precision, int)`. `/` keeps the fraction: `7 / 2` is 3.5 even for two
integers, where PostgreSQL's integer division gives 3 (the integers are cast to
`numeric`). `div(a, b)` is the integer quotient, truncated toward zero.
`scalar(<pipeline>)`, `has(<pipeline>)` / `lacks(<pipeline>)`.
A `json` or `jsonb` column is read with PostgreSQL's operators: `specs -> 'panel'` is json,
`specs -> 'panel' ->> 'watts'` is text (cast it for arithmetic: `cast(x ->> 'watts' as num)`;
compared or computed with a number, such a field gets that fix in the program's own words),
and `->> 0` takes an array element. A dotted path past a json column reads the same field:
`specs.panel.watts` is `specs -> 'panel' ->> 'watts'` (keys are case-sensitive), and so are
`specs['panel']['watts']` and `specs['panel'].watts`; any other subscript reads json
(`specs.tags[0]` is `specs -> 'tags' -> 0`). `jsonb_extract_path_text(specs, 'panel', 'watts')`,
`jsonb_extract_path`, `jsonb_array_length` and `jsonb_typeof` (and their `json_` forms) are
there too. A field is nullable even in a `not null` column, since a missing key reads as null.

When the catalog has the column's structure (above), a dotted path uses it:

- A field every sampled value holds as a number reads as one (`CAST(specs -> 'panel' ->>
  'watts' AS numeric)`), and one of booleans as a boolean; a value of another type then
  fails the cast when the query runs, never silently. It behaves as a column of that
  type: compared with text (`= '5'`, `between '1' and '9'`, `?? ''`) it is the same
  error, with the fixes `= 5` and `cast(specs.panel.watts as text)`. Only where text is
  the one reading (a text function's text argument such as `left` or `lower`, `||`,
  `like`) is it the text it is stored as. Cast to int, a whole number converts (3, 3.0)
  and a fraction fails rather than rounding; cast to another type, its text is cast, as
  `cast(x ->> 'k' as t)` is. (jsonb stores a number as written but normalises an exponent:
  `1e2` reads as `100`.) Strings, mixed types, objects and arrays stay text. Explicit
  `->>` stays text, as in PostgreSQL.
- A path whose keys skip levels reads the one key path that ends with them, and an
  observation names it: `specs.watts` is `specs.panel.watts`. The column may be skipped
  too: `watts`, `plants.watts` (a relation's name or alias), or `site.watts` through a
  to-one relationship, when the json columns of those rows hold exactly one such path.
  Several: an `unknown_column` error lists them. A path no sampled value holds is an
  `unknown_column` error with the nearest keys; a key the sample missed is read with
  `jsonb_extract_path_text(specs, 'panel', 'watts')`, which is not checked. A name that means something else is never completed: a
  column (one of the source table's, even after `keep` dropped it), a relationship, the
  name or alias of a row in scope, a `let` binding, or a
  column, derived name or row of an enclosing pipeline (inside `has(...)` a bare `name`
  that is the enclosing row's column stays the error that asks to qualify it, which also
  names the json path).
- `keep specs.panel.watts` keeps the field as a column named `watts`.
- Explicit `->` / `->>` chains and subscripts (`specs -> 'panel' ->> 'watts'`,
  `specs['panel'] ->> 'watts'`) are checked the same way, with the same levels
  (`listed_depth`): an unknown key is an `unknown_column` error with the nearest keys,
  in the operators the program used. They are read exactly as written, so keys that
  skip a level are not completed: `specs ->> 'watts'` is an error whose fixes are the
  one full path, `specs -> 'panel' ->> 'watts'`, and the unchecked
  `jsonb_extract_path_text(specs, 'watts')` for a value outside the sample. An element (`-> 0`) of a path no sampled
  value holds as an array is an error (`json_not_an_array`).
- A path that every sampled value holds as an object or an array, used as one value
  (compared, in `in`, `between`, arithmetic or a cast to a non-text type, also through
  `??`, `lower` and the like), is an error (`json_not_a_value`): read as text it is
  the object's json text, which equals no plain value. The error lists the single
  values below it (`specs.panel.watts`). Testing it with `is [not] null`, keeping it,
  passing it to a json function or matching it with `like` is not an error. Compared
  (`=`, `!=`, `in`) with a literal that is json text (`specs.tags = '["a","b"]'`,
  `specs.panel != '{}'`, `specs -> 'tags' = '[]'`) the field itself is compared as
  jsonb (`specs -> 'tags'`, not its text read back), so the literal's spacing and key
  order do not matter, a row holding a plain string there neither matches nor fails,
  and a `json` column works too; a json `null` there is SQL's null (as `is null` reads
  it), so it equals nothing, is not unequal either, and takes a `??` default; `?? '[]'`
  keeps it json. A path sampled with objects or arrays in some rows and plain values
  in others is read as text everywhere (kept, derived, grouped, sorted, `??` with any
  default), so a string reads `red`, not `"red"`. Comparing the dotted path, or
  something that returns its text as it is (`??`, `coalesce`, `greatest`, `least`,
  `nullif`'s first argument, a `case` branch, `lower`/`upper`/`trim`/`initcap`, a
  derived, kept, grouped or `scalar(...)` column), with a literal that looks like a
  json object or array (`doc.label = '{"color":"red"}'`, in an `in` list too) is an
  error (`json_mixed_path`): the literal is ambiguous. New text made from it (`left`,
  `substring`, `split_part`, `replace`, `||`, `concat`) is compared as the text it is.
  The fixes are the program's own comparison with only the path rewritten (so a path
  inside a `scalar(...)` is still read there): `doc -> 'label' = '...'` for the json
  value (`doc -> 'a' -> 'b'` deeper; a list of json and plain items becomes `(doc ->
  'label' in ('[1]') or doc ->> 'label' in ('red'))`, under `not (...)` for `not
  in`), and `doc ->> 'label' = '...'` for the stored text, which also reaches a string
  such as `"[1]"`. Where the path is inside a function, the json fix says to compare
  `doc -> 'label'` itself; where it was derived or grouped, both fixes are where it is
  read. An explicit `->>` is never refused: it says the text is meant. Compared with a plain value (`doc.label = 'red'`) it is text, as before. Known
  limitation: a `json` (not `jsonb`) column keeps each value as it was written, so an
  object read from it as text (kept, derived, grouped by a derived column) keeps the
  row's spacing, key order and repeated keys, and two rows holding the same object
  can group apart; a comparison with json text, and a group key that is the path
  itself, compare as jsonb and do not depend on it. An object or array used as a group
  key is grouped as json (by value, and a string `"[]"` apart from the array), and the
  key then compares with json text as jsonb (`group o = doc.o : n = count() | filter o
  = '{"a":1}'`). A literal that is not json
  text, a text function (`lower(specs.tags)`), another default, and a column derived or
  grouped from the path (`derive t = specs.tags | filter t = ...`) are the error above.
- A literal compared with a path that lists its values (above) and is not one of
  them is an `unknown_value` error that lists them; a string path with no list gets
  the `value_spelling` probe, as a text column does (optional there, since it reads
  every document).
Strings are single-quoted; a double-quoted word is always an identifier. Dates are
`date '2026-01-31'` and `timestamp '2026-01-31 10:00:00'` (no time zone offset; a
quoted string compared with a date column is also read as a date). A time of day is
`time '19:16:14'` (a `time` column holds one); as in SQL, a date plus a time is a
timestamp (`date '2010-07-19' + time '19:16:14'`), and so is a date minus a time; a
time minus a time is a duration, and a time plus a duration is a time. A literal out of
range (`time '25:00'`, `date '2026-02-30'`) is an error. Durations are
`90d`, `12h`, `3mo`, `2y` (`s min h d w mo y`). Numbers may use an exponent (`6.957e8`); an integer past 64 bits is `numeric`.

**A date means the whole day.** Where a timestamp (with or without time zone) is compared with a
date, the comparison is by day, unlike SQL, which reads the date as its midnight:

| Written | SQL |
|---|---|
| `sold_at <= date '2025-01-31'` | `sold_at < DATE '2025-02-01'` |
| `sold_at > date '2025-01-31'` | `sold_at >= DATE '2025-02-01'` |
| `sold_at = date '2025-01-31'` | `sold_at >= DATE '2025-01-31' AND sold_at < DATE '2025-02-01'` |
| `sold_at != date '2025-01-31'` | `sold_at < DATE '2025-01-31' OR sold_at >= DATE '2025-02-01'` |
| `sold_at between date '2025-01-01' and date '2025-01-31'` | `sold_at >= DATE '2025-01-01' AND sold_at < DATE '2025-02-01'` |
| `sold_at < date '...'`, `sold_at >= date '...'` | as written: the start of the day |

- `in` and `not in` read each date of the list so (a list of more than 32 separate days is written
  `CAST(sold_at AS date) IN (...)`), as do `not between`, `same` and `in (<pipeline>)`. It holds
  wherever a condition may stand: `filter`, `join ... on`, `case`, an aggregate's or a window's `where`.
- A date is a `date` literal, a quoted `'2025-01-31'` (or `'20250131'`), a date column or expression
  (`current_date`, `cast(x as date)`), or a date plus or minus whole days, weeks, months or years. A day
  quoted another way (`'2025/01/31'`, `'Jan 31 2025'`) is refused beside a timestamp, with the ISO form as
  the fix.
- **A time of day is exact:** `sold_at <= timestamp '2025-01-31 00:00:00'` stops at midnight, and so does a
  quoted string with a time in it. Each bound of a `between` and each item of a list is read by what it is.
- What a function returns keeps its type: `date_trunc('month', d)` is a timestamp and is compared as one, which
  "this month" (`t >= date_trunc('month', now())`) and "has a time of day" (`t != date_trunc('day', t)`) need.
  But a range that ends on one may lose its last day: `sold_at <= date_trunc('month', d) + 1mo - 1d` stops at
  that day's midnight. So where `<=` or the end of a `between` is computed from `date_trunc`, or from a date
  and a duration not known to be whole days (`billed_on + term`), or is a date in one case and a time in another
  (`closed_on ?? now()`), and the answer is another with the whole of that day in it, it is withheld
  (`partial_day`, below). `t <= date_trunc('day', t)`, whether `t` is a midnight, is not asked about. The fix says which is meant: `sold_at < ...` stops
  before the day, `sold_at <= cast(... as date)` takes it in, `cast(... as timestamp)` is the midnight itself.
  `now()` and a `timestamp` literal are moments and are not asked about.
- The rule is about the pair and not about which side is the column: `due_on < now()` leaves out what is due
  today, `due_on = now()` is what is due today, and `due_on in last(7d)` starts with the whole of its first day.
- The range is on the column as it is, so an index on it serves. An equality with another column
  (`join promo as p on sold_at = p.starts_on`) compares dates, `CAST(sold_at AS date) = p.starts_on`. A key
  of timestamps does not make such a join to one row, since several may fall on one day; a key of dates does.
- When a `between` or a `<=` ends on the first of a month and rows of that day are in it, the answer says so
  (`whole_day`, below): `between date '2025-01-01' and date '2025-02-01'` includes 1 February.
- Not covered: text columns (cast them), and `nullif(sold_at, date '...')`, which stays PostgreSQL's.
- Known gaps, all at the edges. Where a zone's clock goes back over midnight (Havana, one night a year), that
  midnight comes twice and PostgreSQL's `date '2025-11-02'` is the second: beside a constant date a `timestamp
  with time zone` in the hour between counts to the day before, where `=` with a date column, `same` and `in
  (<pipeline>)`, which cast the timestamp, count it to its own day. Two infinities: `'infinity'` is not on or
  before the date `'infinity'`, and is both equal to it and after it. And the last date there is (5874897-12-31)
  has no next day: `<=` and `>` with a column that holds it stop with "date out of range".

**Time zones** (`docs/design/time.md` TM-3). A catalog may name the zone the business's days
begin in, and columns kept in another:

```json
{"time_zone": "America/Los_Angeles",
 "tables": [{"name": "sale_order", "columns": [
   {"name": "date_order", "type": "timestamp without time zone", "stored_in": "UTC"},
   {"name": "paid_on", "type": "timestamp with time zone", "date_in": "UTC"}]}]}
```

- `time_zone`: every program, and every probe, runs with it as the session's zone, so its day,
  month or `now` is that zone's whatever the server's or the connection's setting. A
  `timestamp with time zone` needs nothing more. Outside a transaction (`begin` unset) the
  connection's zone is put back afterwards. A zone the server does not know stops the run with
  `error`.
- `stored_in`: a `timestamp without time zone` whose clock times are another zone's (Odoo
  keeps UTC). It is read as the moment it names, once, where the table is read: a filter, a
  group, a cast or a shown value all see that moment, shown with its offset. It needs
  `time_zone`. An order at 20:00 on 31 January in Los Angeles, stored as `2026-02-01 04:00`,
  is January's.
- `date_in`: a timestamp written as midnight in that zone for a date (a load that stores
  dates as midnight UTC). It is read as that date, where without it Los Angeles would see the
  afternoon before.
- SQL text (`--lang sql`) runs with `time_zone` too, but reads what is stored: a model writing
  SQL converts a `stored_in` column itself.
- `describe` says which zone times are read in and that they are converted already.
  `describe --lang sql` gives a model writing SQL the stored types instead, with the expression
  that reads each such column (`read as: (date_order AT TIME ZONE 'UTC' AT TIME ZONE
  'America/Los_Angeles')`), which gives the right day whatever zone the SQL's session has. That is
  a clock time, so for elapsed time it gives the moment as well (`moment: (date_order AT TIME ZONE 'UTC')`).
- `compile --sql` prints the `SET TimeZone` the SQL needs before it. A library caller running
  `Output.sql` itself sets the session's zone to `Catalog::time_zone` first.
- A table with such a column is read through a subquery of all its catalog columns, so an index on
  the stored column does not serve a filter on it, and a column the catalog lists but the server's
  table lacks makes every query on that table an error (refresh the file with `--merge`).
- `pipette catalog` says so on stderr when the session's zone is not a name a catalog can hold
  (a POSIX zone such as `<+05>-05`). `--merge` drops `stored_in` from a column that has become
  a `timestamp with time zone`.

**What the database means** (`docs/design/catalog_definitions.md`). A catalog file may hold text for the
model beside the schema, all of it optional:

```json
{"about": ["Tamarack sells camping gear to shops.", "The fiscal year runs from 1 May to 30 April."],
 "tables": [{"name": "account_move", "description": "One row per invoice, bill or credit note.",
   "columns": [{"name": "state", "type": "text", "description": "Only 'posted' counts."}]}],
 "definitions": [{"name": "invoiced_sales", "says": "customer invoices less credit notes, before tax",
   "also_called": ["revenue", "billed"],
   "pipette": "account_move | filter state = 'posted' | group : v = sum(amount_untaxed_signed)",
   "sql": "select sum(amount_untaxed_signed) from account_move where state = 'posted'"}]}
```

- `pipette describe` prints `about` first, each description under its table or column, and the
  definitions last, each with its `pipette` query. A word that several definitions answer to
  (`also_called`, or a name) is pointed out, so the model picks one and says which.
- `describe --lang sql` prints the tables as `CREATE TABLE` declarations, to be read and not run (tables in the
  catalog's order, types as it spells them), with values, descriptions and
  readings as comments, and each definition's `sql` query. A definition without a query in the language asked for
  shows only what it `says`, which is the one field it needs beside its `name`.
- A definition is a whole query for the model to adapt, not something to call. A program that
  uses its name as a table, a column or a function gets the usual error, with the meaning and the query to write out
  if that is what was meant. In SQL text the server finds that first, and `run --lang sql` adds the same to its
  refusal. Neither is added when the program gives something that name itself.
- A query may hold `{D}` and the like, with example values in `params`: `{"D": ["date '2026-04-30'"]}`.
- The compiler checks nothing against this text, and does not yet check that the queries run. `catalog --merge`
  keeps it.

**What the business settled once** (`docs/design/default_settings.md`). `"defaults": {"ties": "keep"}` in the catalog
file says what a `take` without `ties:` does with rows that tie at the cut (*Ties*, below). `keep` is the only
value: which columns break a tie differs by table. `describe` tells the model to leave `ties:` out unless the question
says otherwise, and `describe --lang sql` to write `FETCH FIRST 5 ROWS WITH TIES`; SQL text is checked as before, and the
advice names the default. A catalog has no default until someone writes one, and `catalog --merge` keeps it.

`"form"` beside it holds sentences on how answers are written:

```json
"defaults": {
  "ties": "keep",
  "form": [
    "Amounts have two decimals, percentages one. Rank and compare before rounding.",
    "Write a month as 2026-05 and a quarter as 2026 Q2."
  ]
}
```

`describe` prints them for either language, under "How answers are written, unless the question says otherwise". They are for the model:
nothing checks that an answer follows them. Leave ties to `ties`, and say what a word means in a definition.

**A choice many questions make** (`docs/design/coverage_step.md`). Is the question about both shops or one of them, about all products
or only the goods? A program or query that leaves this out runs, and its answer covers all of them. `choices` in the catalog file lists such choices, and
`run --review` then tells the model what the answer covers:

```json
"choices": [
  {"name": "kind of product", "covers": "both goods and services",
   "reads": ["sale_order_line", "purchase_order_line"], "and_reads": ["product_product"],
   "stated_by": ["product_template.type"],
   "narrowed_by": ["product_template.name", "product_product.default_code", "sale_order_line.product_id",
                   "purchase_order_line.product_id", "product_category.name"]}
]
```

- **When it applies:** the program reads one of the tables in `reads`, also by a path, and one of those in `and_reads` if there are any.
- **`stated_by`** (`table.column` or `table.*`): such a column states the choice as a condition, a group or part of a calculation, and when the program returns it. As the key of a join it says nothing: the keys
  behind a path, a comparison of two columns, `x in (... | keep y)`, and a column that is only kept or renamed for such a join. A null test says nothing either.
- **`narrowed_by`:** such a column counts only where it is held to a value with `=`, `<` and the like, `in`, `like` or `between`, or is a condition by itself (`filter is_storable`, `where is_storable ?? false`). `product.template.name = 'Lamp'` counts, also when the name is
  renamed first, read with `->>` or a dotted name, or inside `lower`, `cast`, `split_part`, `max` and the like. `!=`, `not in` a list of values, `not like` and `not (name = ...)` do not count: without gift cards there are still both kinds. A program
  about one product by its name covers only that product; one that only shows the name still covers both kinds. List every column that can pick a product out, its code and its id too: with one missing, the note will be wrong for programs that use it.
- If the choice is unsaid, `review.text` says `kind of product: both goods and services`, and that nothing is missing if the question is about all of them. Nothing is refused, no answer
  changes by itself, and the person need not see it: many right answers get the note.
- A table or column that is not in the catalog is an error. `catalog --merge` keeps the list. SQL text has the same rules: a column that a CTE or a subquery only passes on says nothing until it is used.
- Mark only choices where both readings are common. For rows nearly every question leaves out, such as drafts, write a definition.

**A date moved by whole days, months or years is a date** (`d + 30d`, `date '2025-01-01' + 1mo - 1d`,
`d + n * 1d` with a whole `n`), where PostgreSQL makes a timestamp of it. So it shows as `2025-03-02` and not
`2025-03-02 00:00:00`; `(d + 30d) - d2` is a whole number of days and not a duration (compare it with `5`,
not `5d`, and without `date_part`: both are errors); and a `series` between such dates holds dates. With part of a day (`d + 12h`,
`d + 0.5 * 1d`) it is a timestamp, as is any timestamp plus a duration. A value that is a date in one branch
and a timestamp in another (`case`, `??`, `coalesce`, `greatest`, `least`) is a timestamp.

A to-one relationship is followed by name inside an expression: on `orders`,
`customer.region` is the region of the order's customer, and `customer.referrer.name`
follows two. The value is null when a link is missing, so it takes a null policy like
any nullable column. As a `group` key it is read as SQL writers read it, through a join:
`product | group category.name : ...` leaves out the products with no category (as
an inner join does) and reports how many; `nulls: group` keeps them as a group of
their own, and `nulls: drop` also drops a category whose name is null. A nullable
column of the row itself as a key keeps SQL's null group (a `null_effect` check, as
before). A to-many path is not a value (`to_many_path`): aggregate it or
test it with `has(...)`. Among a `group`'s aggregates, `join` the relationship first.

Aggregates are `count sum avg min max bool_and bool_or stddev stddev_pop stddev_samp variance
var_pop var_samp`, `median(x)` and `percentile(x, 0.9)` (P90, interpolated: SQL's `percentile_cont`, whose own form is
read too), and those of two values of each row: `corr(x, y)`, `covar_pop`, `covar_samp`, and
`regr_slope(y, x)`, `regr_intercept(y, x)`, `regr_r2(y, x)` with the value explained first, as in SQL. The
last two groups take no `distinct` and are not computed over a window, and those of two values only range over a group's
rows. A `median` of exact numbers is exact. The server computes `percentile` and the pairs in double precision, so a P90 of
exactly 0.1 may come out as 0.0999999999999943: compare it with a rounded value (`round(p, 6) >= 0.1`). `take` looks for such
near-ties itself. All take a condition
(`sum(total) where status = 'shipped'`) and `nulls: skip` (for two values: a row without both is left out), and
the others `distinct`. In `name = <expression>`
(a `derive`, a group's aggregates) the condition runs to the end of its `and`/`or`
chain, so combine two aggregates as `(count() where a and b) / count()`. In a `filter`
it is a single condition; parenthesize a compound (`where (a and b)`), since a bare
`and` after it belongs to the filter.

- Inside `group ... :` they range over the group's rows. `count(orders)` counts the rows
  of the joined relation `orders`.
- Anywhere else they range over a **relationship path, per row**: on `customer`,
  `count(orders)` is this customer's orders (0 if none) and `sum(orders.items.qty)`
  follows two relationships. The argument may be an expression over one path:
  `sum(items.qty * items.price)`.
  As in any dotted path, the path may start with a table's name when exactly one
  relationship of the row leads to that table (`max(player.height)` for the
  relationship `player_api`); with two, name the relationship. A bare name
  (`count(player)`) must be the relationship's own.
- In a `filter`, `derive`, sort key or group key of the program's own pipeline, such an
  aggregate is one grouped pass over the path joined to the row (`LEFT JOIN (SELECT
  customer_id, COUNT(*) ... GROUP BY customer_id)`), not a subquery run once per row,
  which took 98 s on a table whose foreign key had no index. The values are the same
  (a count is 0 and the other aggregates null when there are no related rows). It stays
  a subquery when its condition or argument reads the enclosing row
  (`count(orders where placed_at > customer.created_at)`), when the value or the
  condition could raise an error on some row (a cast, a division, most function
  calls: the grouped pass reads related rows of rows filtered out too), for an
  aggregate over a pipeline, and inside a sub-pipeline or a window. What counts as
  safe: columns, literals, comparisons, `and`/`or`/`not`, `+ - *`, `??`, `is null`,
  lists, `case`, `lower`, `upper`, `trim`, `length`, `char_length`, `date_part` with a
  named unit, and `like`/`ilike` against a literal pattern. One risk is accepted:
  `+ - *` can overflow on a related row the subquery would not have read.
- When the rows were narrowed before the stage (a `filter`, a `join`, a `take`), the
  grouped pass reads only the related rows of the keys they can have
  (`WHERE customer_id IN (SELECT customer.id FROM customer WHERE ...)`), so a few rows
  do not aggregate the whole related table. A condition that reads another such
  aggregate is left out of that restriction (a wider set of keys gives the same
  values).
- Among a group's aggregates a per-row aggregate is refused (`per_row_in_group`: a
  group holds many rows), unless the keys include a key of the rows, so each group is
  one row: `employees | group employee_id : n = count(reports)`.

Inside a sub-pipeline (`has(...)`, `scalar(...)`, an aggregate's condition), a column
of the enclosing row is written qualified (`customer.created_at`). A bare name refers
to the inner relation, or to a column the program itself named with `derive` or
`group`; it never silently falls back to a table column of the outer row. When the
sub-pipeline reads the same table as the enclosing row, a qualified name fits both and
is refused (`same_name_rows`): rename the inner source (`orders as o`), after which
`orders.` is the enclosing row.

A to-one relationship path may start at the enclosing row too, and reads that row's one
value: in `order_lines | ... scalar(rates as r | filter r.currency_id =
order_lines.order.currency_id | ...)`, the currency of this line's order. The enclosing
row may be any number of sub-pipelines out. A path that two rows could mean is refused:

- `same_name_rows`: the enclosing row is called what the inner row's own relationship is
  (`staff as boss | ... staff as e | filter boss.area.name = ...`), unless both are one
  row (a `customer`'s `orders`, whose `customer` it is).
- `ambiguous_row`: the row's name is left out (`customer.region` for
  `orders.customer.region`), and another enclosing row has that relationship too, a row
  nearer by leads to one of that name another way, or its json column has such a key. The
  error lists each reading in full. With no other reading the short form is accepted; if
  the inner row has that relationship, it is its own.
- `ambiguous_row` too for the old name of a renamed row that has a relationship called the
  same: in `employees | filter has(manager as m | filter manager.salary > 5)`, the manager
  (`m.salary`) or the manager's manager (`m.manager.salary`). A renamed row's old name is
  otherwise still its name in its own pipeline (`has(items as i | filter items.qty > 1)`);
  a pipeline or an aggregate's `where` inside that one writes the new name (`i.qty`).

An aggregate over a group must read something of the rows it counts. One that reads only
the enclosing row (`scalar(rates | group : n = count() where orders.total > 60)`) is
refused (`outer_aggregate`), also when that value was named first (`derive v =
orders.total`): PostgreSQL would compute it over the enclosing query, whose rows it folds
into one. The condition goes in a `filter` before the `group`. The same holds for an
aggregate over related rows (`sum(orders | keep v = customer.id)`).

The source of `has(...)`, `lacks(...)` and an aggregate's sub-pipeline is a relationship
of the enclosing row when one has that name (`has(orders)`: this customer's orders).
A table that is not one is read whole, so such a sub-pipeline must refer to the enclosing
row (`has(orders as o | filter o.customer_id = customer.id)`); one that never does gives
every row the same answer (SQL's uncorrelated `EXISTS`) and is refused
(`unrelated_source`), with the relationship paths that do lead to the table: on `event`,
`has(expense | ...)` is refused and `has(budget.expense | ...)` or
`has(budget | filter has(expense | ...))` suggested.
The source of `scalar(...)` and of `x in (<pipeline>)` is the table of that name, as a
sub-query in SQL would read it: `scalar(orders | group : m = max(total))` is the largest
total of all orders. `x not in (<pipeline>)` ignores nulls among the pipeline's values,
where SQL's `NOT IN` would then match nothing.

More SQL spellings are accepted with SQL's meaning: `<>`, `||`, `current_date`, `x::type`
(binding as in SQL, tighter than any operator; `x ->> 'k'::int`, which casts the key, is
refused), `x['k']` and `x[0]` (above), `a ^ b` and `a ** b` for `power(a, b)` (tighter than
`*`; `-a ^ b` and `a ^ b ^ c`, which SQL reads differently from arithmetic, are refused),
`pow`, `count(*)` for `count()`,
`count(orders where status = 'open')` (the condition inside the parentheses), a computed
column in `keep` (`keep first || ' ' || last as name`), a relation's table name as its
qualifier after a join by a differently named relationship, and `group name = <expr>`
reusing an existing column's name. `ties: break(<cols>)` with columns that are not known
to identify a row is accepted and checked on the data: the answer is withheld only when
rows really tie at the cut on the sort keys and those columns together.

### Ties

`take 5 by revenue desc` does not say what to do when rows 5 and 6 have the same revenue.
Pipette asks for a rule (`ties: keep`, `ties: break(<cols>)` or `ties: error`) only when it
matters:

- **No tie is possible, or none could show.** The sort keys contain a key of the relation, or
  no later stage reads, and the program does not return, any column but the sort keys: in
  `orders | take 3 by total desc | keep total` the tied rows look the same. That needs sort
  keys that are columns, and whose equal values say the same: not intervals (`30 days` and
  `1 mon` are equal in order), json, types the compiler does not know or values computed from
  one (`x ?? 'none'`), text whose collation is not deterministic, nor numbers the program turns
  into text (1.0 and 1.00).
- **Otherwise the data decides.** Rows `n` and `n+1` tie: the answer is withheld (`take_ties`)
  with the three rules to choose from. They do not: the answer comes, with no note.
- **The catalog can say `keep` for everyone** (`"defaults": {"ties": "keep"}`, below). Where rows
  tie and the taken rows are themselves the answer, all the tied ones are then returned, with a
  note: `rows tie at the cut, so 6 rows are returned instead of 5 (the catalog's default, ...)`.
  A rule the program states wins. The default is not used, and the question is asked, where a
  later stage would change its result with a row more (`group`, `filter`, `join`, another `take`, a
  window or an aggregate), in a `let` or a branch, where the sort key is rounded or made of a rounded value (a
  `cast(x as int)` and `div` round too), and where the tied rows have no
  value in any sort key, which would return every row without one. The program's other checks
  (a null in a comparison, say) run for the tied rows as well, before they are returned.
- **Where no check can run, the rule must be stated**: in a sub-pipeline (`in (...)`, `has`,
  `scalar`), and for `compile --sql`, which prints SQL for someone else to run.

Where the `take` is the last stage that chooses rows (only `keep`, `sort` and row-wise
`derive` follow), `pipette run` finds the tie in the answer's own query, which reads one row
more; no second query runs. This also serves `ties: error`, and `ties: break` on columns that
identify a row. Where tied rows are kept (`ties: keep`, or the default), the query runs once more only if there is a
tie, to fetch them all. Where a stage follows that would
change its answer with a row more (`group`, `filter`, `join`), a separate query looks at the
top `n+1` rows. For a `take` with no rule stated it runs under `--probe-timeout-ms`, and one
that does not finish withholds the answer and asks for the rule. A sort key that was rounded
may have made the tie itself; the message then says so first.

Floating-point sums that ought to be equal can differ in their last digits, depending on the
order the rows were added up in. Where a sum or average of floating-point numbers is (part of)
the sort key and no rule is stated, or `ties: error`, or `ties: keep` where the taken rows are the answer, two values that differ only by about that
much (one part in 10^12, for `real` one in 1,000) tie. Rows are kept only by the narrower margin: averages of
`real` numbers such as 4.5 and 4.498 are not returned as tied, but a stated `keep` notes that they may be, and without a stated rule the question is asked. In each case the message advises adding exact
numbers up, `sum(cast(x as num))`. `numeric` columns do not have the problem. Not seen are
such ties under `ties: break`, under `ties: keep` where a stage that adds up or filters follows, before a second sort key, and between sums
that cancel out to nearly zero.

These checks exist because of answers that were silently wrong in evaluation runs:

- **Spelling of a text literal** (`value_spelling`, fails). `race = 'human'` when the
  column holds `'Human'` matches nothing and returns an empty answer. For `=` and `in`
  against a text column or json string path with no listed values (directly or through
  to-one relationships), a probe asks the data: it fails only when no row has the
  literal and some row has it in another letter case or with spaces around it, and
  names what is stored. A value that is simply absent is not reported. It runs in a
  filter's `and` chain, in an aggregate's `where` (`count() where status = 'open'`),
  and in a sub-pipeline's filter wherever the sub-pipeline is (`lacks(...)`, under
  `or`, `not in (...)`), since emptying its rows changes the answer there too; not
  under `or` or `not` inside the same condition. In an aggregate's `where`, a
  sub-pipeline and on a json path the lookup is optional (skipped if it runs too long).
- **An operand null on every row** (`all_null`, fails, also with `--observe-nulls`).
  A null site that states no policy (a nullable operand of a comparison: `=`, `<`,
  `in`, `like`, `between`, `in last`; not an aggregate's argument, a group key or a
  sort key) whose nulls are the data's (a nullable table column read
  directly or through to-one relationships, a json field, `jsonb_extract_path_text`)
  and that is null on all the rows that reach it, at least 5 of them, has nothing to
  work with: usually a json key no value holds or the wrong column. A stated policy
  (`??`, `nulls: skip`, `is null`) is the program's answer for those rows and is not
  checked, nor are nulls the program makes (`nullif`, a `case` without `else`, an
  aggregate) or that come from the optional side of an outer join. With
  `--observe-nulls` other null counts stay observations; an answer column that is all
  null is not checked by this rule.
- **Rows sent to a `case`'s `else` by a null** (`case_null_else`, fails, also with
  `--observe-nulls`). In a `case` with two or more `when`s (it sorts rows into groups), a
  row on which no `when` is true and some `when` is unknown because a value it tests is
  null gets the `else` (or the null a `case` without `else` gives). It fails only when
  rows whose tested values are all there reach the `else` too, so the null rows are
  mixed into a group of real values: `case when delay < 2 then 'on time' when delay <
  24 then 'late' else 'very late' end` puts every row with no `delay` into 'very late'.
  When the `when`s cover every value (`when d > 30 ... when d <= 30 ...`), only the
  null rows reach the `else`, which was then written for them, and it passes. The fixes
  are `when delay is null then ...`, `delay ?? <default>`, or filtering the nulls out
  first; any of them, a `when` that tests the column for null, or a top-level conjunct
  that compares the column or tests it `is not null` (`and`, not `or` or `not`) of the
  same filter or of the aggregate's `where` the `case` is in (it drops those rows
  anyway) lifts the rule. A filter's `x is null or ...` does not (the null rows may
  still reach the `case`).
  Only a column that two or more `when`s test counts: tested by one, the `else` means
  "not that", which a null usually is meant to be (`case when x > 5 then 1 else 0 end`,
  `case when status = 'open' then ... when total > 300 then ... else ... end` for
  `total`). The rows counted are those the `case` decides: in a filter or `where`,
  where the other side of an enclosing `and` holds (under `not`, or as a value, every
  row), where the aggregate's `where` holds, and, for a column of the optional side of
  an outer join, where the join found a row (a row with no match is "no match", the
  `else` as written; a column `not null` in its table is not checked there; matched
  rows are told by the side's key, a `not null` column or the column its relationship
  joins on, and a side with none of them has its tests left out). In a filter's or
  `where`'s `and` chain (not inside a `case`, a function's arguments or the value
  tested by `in`), a `case` compared for
  equality, or with `in`, with literals none of which is its `else` value
  (`(case ... else 'hi' end) = 'lo'`, `in ('lo', 'mid')`; compared as values, so `3`
  and `3.0` are one) is not checked: its `else` rows are dropped whichever group they
  were meant for. Under `not` or as a value it is. An `or` whose other side is `x is
  null` for the column tested (`total is null or (case ...) = 'low'`) lets those rows
  through whatever the `case` gives, so it lifts the rule for the `case` inside it (an
  `or` beside it in an `and` does not). A later filter stage that drops the null rows
  does not lift the rule (state it in the `case` or filter the nulls first). Not yet
  checked: a `case` inside a sub-pipeline (`has (...)`, `scalar (...)`, a related-rows
  aggregate).
- **A `group` of one-row groups** (`regroup_one_row`, error). After `group k` with no
  aggregates (or `distinct`), the rows are one per `k`; a later `group` by the same
  keys (in any order, filters between allowed) that counts, sums or averages its rows
  gets 1, or the row's own value, in every group. The fix is to aggregate in the first
  group (`group k : n = count()`).
- **An aggregate's `where` that the filters before its group contradict**
  (`where_never_true`, fails, also with `--observe-nulls`). `order_items | filter <January>
  | group product_id : feb = count() where <February> | filter feb = 0` keeps January's
  lines and then counts the February ones among them: there are none, so every count is 0
  and the answer is every product ordered in January. A probe is made only where the
  compiler proves that no row can meet both the filters written before the `group` and the
  aggregate's `where`, on any database: for some expression that both compare with literals,
  the values the filters allow it and those the condition asks for share none
  (`order.placed_at` in [2025-01-01, 2025-02-01) and in [2025-02-01, 2025-03-01)). Where they
  only overlap (`filter amount > 100 | group c : small = count() where amount < 150`, or a
  gap in the data: `filter placed >= <2024> | group c : q1 = count() where placed <
  <April 2024>`), or read different expressions, there is no probe: a rule of the data often
  ties the two (`orders | filter status = 'delivered' | group rep_id : missing = count() where
  delivered_at is null` counts what should be none, and 0 is the answer). What it reasons
  about:
  - Atoms are `x <op> literal` (`=`, `<>`, `<`, `<=`, `>`, `>=`, either way round), `x [not]
    between a and b`, `x [not] in (literals)` and `x is [not] null`. An `and` meets its
    sides' sets; an `or` joins the sets of an expression both branches constrain. A
    condition that is an `or` needs every branch disproved.
  - A literal is read only as PostgreSQL compares it:
    - Numbers are compared exactly. On a value that is not an integer, a literal may have
      at most 6 significant digits and 2 decimals, because a `real` or `money` column
      rounds one with more and two such literals could round to one value. `floor`,
      `ceil`, `round` and `trunc` of an integer are doubles in PostgreSQL, which round
      above 2^53, so any function's value but `abs`, `length`, `mod`, `coalesce`,
      `nullif`, `greatest` and `least` counts as not an integer, as does a column whose
      table column is not known (one of a joined pipeline).
    - Beside a `real` column a comparison reads a decimal literal as a `real` (the compiler
      writes `CAST(0.1 AS real)`) but `between` reads it as a double, so 0.1 is two values.
      A list of two or more items reads every item at the type it shares with the left
      side, which is `real` beside any value that may be one: the column, a column derived
      from it (`derive p = r`), what a function, an operator, a `case` or `??` makes of it
      (`coalesce(r, 0)`, `abs(r)`, `-r`, `r + r`), or a value whose columns are not known;
      integers too (`r in (0.5, 1000150000)` reads 1000150016). A literal read as a `real`
      is taken only where it is one exactly (0.5, 2.25, 1000). A list of one is `=`, which
      reads a double, and a cast is never a `real` (`cast(x as real)` is a double).
    - Dates and timestamps are compared as times. A date beside a date is its midnight; a
      date beside a timestamp is its whole day, from its midnight up to the next one (above),
      and a timestamp beside a date column is its day. Only the full-width ISO form is read
      (`date '2024-04-01'`, `timestamp '2024-04-01 10:30[:00[.5]]'`);
      PostgreSQL reads `date '04-01-24'` as 2024-04-01 under its default `DateStyle`.
      Beside a `timestamp with time zone` (or a `timestamp` the catalog does not say is
      `without time zone`, or a function's time: `date_trunc` of a date is one), a local
      time is converted in the session's zone, and in the hour a spring change skips,
      02:30 comes after 03:00 (Los Angeles, 2024-03-10: 10:30 and 10:00 UTC). There only
      midnights are read, which keep their order; a time of day proves nothing. `pipette
      catalog` writes the type PostgreSQL reports, so a catalog it made says which. Two
      gaps remain, where a proof can be wrong and a correct answer refused: a zone that
      skips a whole day, whose midnight is then the next one's instant (Pacific/Apia skipped
      2011-12-30, so `ts <= timestamp '2011-12-30 00:00'` and `ts >= date '2011-12-31'` meet
      there; `ts <= date '2011-12-30'`, which ends where the 31st starts, does not),
      and a POSIX zone a session may set (`SET TimeZone = 'AAA+23BBB-23,M3.2.0,M11.1.0'`)
      whose change moves the clock by more than a day, where two midnights cross.
    - Texts are compared for equality only, since a range of texts depends on the
      collation, and two literals that a case- or accent-insensitive collation, `char(n)`
      padding or a uuid's spelling could make one value are taken as equal. A column whose
      collation is nondeterministic (ICU, `deterministic = false`: under numeric ordering
      '01' is '1') may make any two texts one value: `pipette catalog` marks one
      `"deterministic": false`, and no text is read beside a value made from it (`lower(code)`
      too), nor, while the catalog has one, beside a value whose columns are not known. A
      catalog without the field (all made before it) reads as deterministic, as
      PostgreSQL's collations are unless declared otherwise.
  - Nothing is compared across types: a date with a string, or a json path read as a number
    with the same path read as text. A json object or array is compared as `jsonb`, where
    `[7]` is `[7.0]` and an object's keys have no order: such a literal proves nothing.
  - An expression is the compiler's, compared as a tree, not as SQL text. A derived column is
    its expression, and a relationship's column read through the join a filter made is that
    column (`order.placed_at` in both). Each json path is its own value (`doc ->> 'kind'` is
    `doc.kind`). A function call is opaque and equal only to the same call:
    `date_part('month', placed) = 1` and `= 2` contradict, but `date_part('year', placed) =
    2024` and `date_part('quarter', placed) = 1` do not, nor do `placed < <February>` and
    `date_part('month', placed) = 2`.
  - A condition that reads a sub-query (`has`, `lacks`, `scalar`, `in (pipeline)`, or a
    to-one lookup it makes for itself) is not proven.
  - A filter is split at its own top-level `and`s; `between ... and ...`, a `case`, a
    literal and a quoted name each stay inside one conjunct. Each conjunct is the SQL the
    compiler made of it, json casts included.

  The data then says whether the empty value could be other than the answer. In the same
  snapshot, over the groups the answer returns (a filter on the groups after the `group`,
  SQL's HAVING, is applied), the probe first checks that the condition is true on none of
  the rows the aggregate reads. If so, it counts each group's rows of the same tables
  without the conjuncts that contradict the condition, keeping the other filters and the
  conditions the group adds itself (a key's link that must be there, `nulls: drop`). It
  fails when a returned group has a row the condition is true on: "the filter keeps
  `order.placed_at` in [2025-01-01, 2025-02-01) and the condition asks for `order.placed_at`
  in [2025-02-01, 2025-03-01), so `count() where ...` is 0 in every group; without that
  filter, 94 of the 103 groups have 237 rows the condition is true on". A contradicted condition that no row meets
  even then (no line is from June) gives the zero the data holds, and the answer is returned.
  The groups read and their rows before the filters are matched by one GROUP BY over both,
  so the group of no key (`nulls: group`) is counted like the others.

  The fixes: give the filter's condition to the aggregates that need it as their own `where`
  (`group product_id : jan = count() where <January>, feb = count() where <February> |
  filter jan > 0 and feb = 0`), or ask it of each row with `has(...)` and `lacks(...)`
  (`products | filter has(order_items | filter <January>) and lacks(order_items | filter
  <February>)`); where the 0 (or null) is the answer, write that value instead of the
  aggregate. The conditions of one group that contradict the same filter conjuncts are read
  by one probe query, in which the filters (a list of thousands too) are written once, with
  a finding for each condition the data shows. Aggregates with the same `where` share a
  finding, which names each aggregate the answer reaches and its empty value (0 for a
  count, null for a sum).

  A probe is made only for an aggregate whose column the answer reaches: an answer column,
  or a filter, sort, take, join or group key that shapes the answer's rows, along what the
  answer uses (an aggregate dropped by a `keep`, read only by a `derive` that is dropped, or
  held in a `let` that the answer does not use, changes no answer). After a stage other than
  a filter on the groups that changes which rows are returned (a `take`, a `join`, a
  `distinct`, or a filter after a sub-query, which is what a filter on a column derived after
  the `group` is: `group ... | derive y = x + 1 | filter y = 1` reads the group as a
  sub-query), or for a group in a `let`, the groups counted are not known to be those
  returned. The finding is then a note, which says whether the filters on the groups were
  applied. The probe is `optional`: a condition that raises on a row the filters removed
  (`discount = 0 and 100 / discount > 1000` where a filter drops the zero discounts), or a
  count past the short probe limit, skips it with a `probe_skipped` note and the answer is
  returned. Its own aliases are chosen to be none of the program's tables.

  Not checked:
  - a `group` without keys (its answer is the value itself, reported as an answer of zeros
    or nulls);
  - a `group` with no filter written before it on the same rows (a filter held in a `let`,
    or put behind a `sort | take`, a window `derive` or a `distinct`, counts as none: the
    group then reads a sub-query);
  - a condition, a key or a filter that reads a window or a per-row aggregate computed for
    the filtered rows (`derive n = count(sale) | group k : idle = count() where n = 0`, `group
    n = count(ord) : ...`, whose join holds only the rows the filters keep);
  - a per-row aggregate over a relationship (`count(orders where status = 'open')` reads each
    row's related rows whatever the filters before it);
  - a window;
  - anything inside a sub-pipeline (`scalar(...)`, `has(...)`);
  - a contradiction whose groups a filter after the `group` removes (`... | filter feb >
    0`): the answer is then empty, and the probe reads only the groups it returns;
  - past 8 different sets of contradicted conjuncts in one group (aggregates that each
    contradict another part of the filters), the further sets.
- **An answer column that is a path's default on every row** (`all_fallback`, a note).
  `categories | filter parent_category_id is null | derive units =
  sum(products.order_items.quantity) ?? 0` when products sit only in the sub-categories:
  from no top-level category does the path reach a product, so every row gets 0. When a
  column of the answer is a `??` default of a literal (or `coalesce(<aggregate>,
  <literal>)`) of an aggregate over a relationship path, alone or with literals
  (`round(x ?? 0, 2)`; renamed by `keep`, or copied by `derive t = s`), and from none of at
  least 5 rows does the path reach a related row, the answer is returned with a note:
  "`sum(products.order_items.quantity)` reaches no related row from any of the 6 rows here,
  so every one took `?? 0` and the answer's column `units` is 0 on every one (a note: right
  when these rows have none, ...; if they should have some, the path reads the wrong rows,
  ...)". It is a note, not a failure, because the data cannot tell the wrong path from a
  filter that picks rows with none: `employees | filter department = 'support' | derive
  sold = sum(orders.shipping_fee) ?? 0` is 16 correct zeros and looks the same. The probe
  counts the related rows whatever the aggregate's `where`: rows that are there but that
  the `where` passes over, or whose values are null, are the data's (a sum of `discount`
  null on every row of the right rows is the stated policy's case, as `all_null` has it).
  Fewer rows are not noted. Not noted either: a default that is not a literal (`?? opened`,
  `coalesce(max(a), max(b))`, a `coalesce` of three); one that is one part of the answer's
  value (`own + below`, where `own` may well be 0 everywhere), or read only by a filter or
  a sort; a later stage that changes which rows are returned (a `filter`, `join`, `group`,
  `distinct` or `take` after it); a default outside the pipeline whose rows are the answer:
  on a join's right side, in a sub-pipeline, or a derive held in a `let` (a fork's branch
  is a program of its own and is checked as one); a default after a filter that keeps only
  rows without the path, or without its first steps (`area | filter lacks(shop) | derive
  revenue = sum(shop.purchase.amount) ?? 0`, or `not has(shop)`, alone or among `and`s,
  until a `join` or a `group`, the group's own one-row aggregates included: the zeros are
  the rows the program chose). That exemption reads the filter's form only: a filter that
  says the same another way (`filter count(shop) = 0`, `filter (sum(shop.purchase.amount)
  ?? 0) = 0`) still gets the note. A default of a group's plain aggregate (its group has
  rows; a `where` true on none is `where_never_true`'s question), of a window's, of a
  `scalar(...)` (a count there is never null), of a column that holds an aggregate (`derive
  t = sum(...) | derive u = t ?? 0`), or of a plain column (`manager ?? 'none'`) is not
  noted. A path aggregate among a group's aggregates where each group is one row (`group
  id : s = sum(shop.purchase.amount) ?? 0`, by the table's key) reads each row's related
  rows, and is noted like a `derive`'s, counted in groups. Its `null_policy` note is as
  before, with two changes: for a group's aggregate (`group k : s = sum(x) ?? 0`) the note,
  and the null check of an aggregate compared among a group's aggregates, count the groups
  and say so (they counted one total over all rows before), and `coalesce(<aggregate>, d)`
  is reported like `?? d`. Those group probes count every group, and a later stage may
  return fewer: a `filter` after the group (SQL's HAVING) may drop the very groups whose
  value is null or raises (a division by a count of 0). So they are `optional` (one that
  raises is skipped with a `probe_skipped` note, never the end of the run), and where a
  stage after the group changes which rows are returned, or the group is not in the
  answer's own pipeline, a null found there is a note, not a failure, and `all_null` does
  not withhold the answer for it. The `all_fallback` probe is `optional`, as
  `where_never_true`'s is.
- **Nulls in a descending sort go last** unless `nulls: first` is written. SQL's default
  puts them first, so `take 1 by total desc` would return a row with no total.

Relationships come from the catalog's foreign keys: `orders.customer_id → customer` gives
`orders.customer` (to-one) and `customer.orders` (to-many). They are never guessed from
column names. Whether one is to-one is derived from the keys.

### Names the catalog derives

- A foreign key read forwards is named after its column without `_id` (`orders.customer`); read
  backwards it is named after the table that points (`customer.orders`).
- A table that points at itself is the exception: the rows that point back are named
  `<table>_by_<forward name>` (`employees_by_manager`, a manager's reports), because the table's
  own name there would read as the row itself. `employees | filter lacks(employees)` is refused
  as ambiguous; write `lacks(employees_by_manager)`, or `employees as x` for the whole table.
- In a `join`, and as the first name of a dotted path, a table's name is accepted when exactly one
  relationship of the relations in scope leads to that table: `player_attributes | join player`
  or `filter player.height > 170` when the relationship is `player_api`. With two
  (`orders.billing_address`, `orders.shipping_address`) the relationship must be named, and the
  error lists them. Elsewhere (`has(...)`, an aggregate) a relationship goes by its own name.
- An aggregate's condition may test related rows: `count() where has(orders | filter total > 5)`.
- Ordering by a text column (`sort`, `take ... by`) asks the data whether the column holds numbers or
  times of different lengths, whose text order is not their order (`'10:00'` before `'9:59'`). If
  so the answer is withheld (`text_order`) with the fix: cast it, or use the numeric column.
  `min` and `max` over a text column are checked per group, on the rows each group aggregates (after
  its filters; for a per-row aggregate, each row's related rows): the answer is withheld only when
  some group's text extreme differs from its extreme in number order (`max` of '9' and '100' is
  '9'), reading each value as a number (digits, an optional fraction) or a time (`m:s`, `h:m:s`, as
  seconds: `min` of '59.123' and '1:20.411' is '1:20.411'). Values that read as neither are left
  out; codes of one length, or zero padded ('007', '10'), pass.
- **A parent's value aggregated over its children's rows.** Among a group's aggregates,
  `sum` or `avg` of a column reached through a to-one relationship (`account | group : a =
  avg(district.a15)`) reads the district's value once per account; so does an expression whose
  columns all come from that parent (`avg(district.a15 ?? 0)`, `sum(cast(district.a15 as num) * 1)`).
  A probe (`parent_over_children`, fail) computes each group's value again with every parent counted
  once, and withholds the answer when a group of two or more parents gets a different one (one
  parent per group, or parents repeated equally often, pass); a parent with more children then
  weighs more, and the fixes are to
  aggregate over the parent (`district | filter has(account | filter ...) | group : avg(a15)`) or,
  when each child row is meant to count, to name the value per row first (`derive v =
  district.a15 | group : avg(v)`, with the aggregate's `where` and `nulls:` kept). A per-row
  aggregate that goes up to the parent and down to its rows (`bond | derive n =
  count(molecule.atom)`) summed or averaged in a later group (`parent_aggregate_summed`) is refused:
  each molecule's atoms are counted once per bond. So is a column that is a linear function of it
  (`m = n + 0`, `n * 2`); a flag computed from it (`case when n > 5 then 1 else 0 end`) is not.
- SQL's `interval '24 hours'` is accepted and means the duration `24h` (one number, one unit).
- A decimal literal compared with a column declared `real` is read at that precision:
  `price = 548.4` is true of a stored 548.4, which in SQL it is not.

### Rows written in the program: `values` and `series`

A pipeline may start from rows that no table holds:

```
values status = 'pending', 'paid', 'lost'
values (code, label) = (1, 'one'), (2, 'two') as m
series n = 1 to 12
series m = date '2024-01-01' to date '2024-12-01' step 1mo
```

- Both ends of a `series` are included. Whole numbers step by 1 unless `step` says otherwise; dates
  and timestamps need a `step` that is a duration.
- The values are literals, or calculations on literals and `current_date`; a column is refused.
- A date series stepping by days, weeks, months or years holds dates; a finer step holds
  timestamps. Months and years are counted from the start (`31 Jan, 29 Feb, 31 Mar`), where adding
  a month at a time would stay on the 29th. A step of nothing, or one that leads away from the end,
  is an error; `series n = 10 to 1 step -1` counts down.
- Not yet: `values` or `series` as an aggregate's argument, and `count(values)` after an outer join.
- The rows are qualified `values.` / `series.` unless `as` names them. A forward `series` is a
  key, and so is a `values` list of plain numbers, strings or booleans that all differ.
- Their use is the answer a `group` cannot give, a row for every value even where nothing matches:

```
series m = date '2024-01-01' to date '2024-12-01' step 1mo
| derive n = scalar(orders | filter cast(date_trunc('month', orders.placed_at) as date) = series.m
                           | group : n = count())
```

### Window functions

A window function is written in a `derive` (or `window`, the same stage under another name), and
later stages read the new column:

```
orders | window rk = rank() over (partition customer_id order total desc) | filter rk <= 3
orders | derive running = sum(total) over (partition customer_id order placed_at, id)
orders | group customer_id : n = count() | derive share = n * 1.0 / sum(n) over ()
```

- `over (partition a, b order k desc, id <frame>)`; every part is optional, `by` may follow
  `partition` and `order`, and the frame is SQL's (`rows between 2 preceding and current row`).
- Functions: `row_number rank dense_rank ntile percent_rank cume_dist lag lead first_value
  last_value nth_value`, and `sum avg min max count` (with an optional `where`).
- **Where the meaning differs from SQL's defaults.** An aggregate with an order and no frame is a
  running one over rows; SQL's default frame also takes in the rows tied with the current one, so
  two orders on the same date would both show the sum of both. `first_value`, `last_value` and
  `nth_value` with no frame see the whole partition; in SQL `last_value` returns the current row.
- **Ties.** When the result depends on which of two tied rows comes first (`row_number`, `lag`,
  a running aggregate) and the partition and order columns are not known to identify a row, a
  `window_ties` check asks the data and fails if any rows tie. `rank` and `dense_rank` give tied
  rows the same value and need no check.
- **Nulls** follow the rule of `group` and `sort`: a nullable aggregate operand or order key
  states its policy (`avg(x) nulls: skip over (...)`, `order k nulls: last`), and rows with no
  partition key share a partition, which is reported when it happens.
- **Frames** are checked: start before end, an `order` present, and `range` only without an
  offset. A value the order already fixes (`first_value(d) over (... order d)`) needs no tie check.
- A window function is refused in `filter`, `sort`, `group` and inside another window, and the
  fan-out rule covers `sum`, `avg` and `count` over a window as it does in a `group`.

### Several results from one input: `fork` and `readings`

A program may end in a `fork`, which continues the pipeline along several named branches, or in
`readings`, a fork whose branches are readings of one question:

```
orders | filter status = 'shipped'
| fork by_customer = (group customer_id : n = count()),
       by_region   = (join customer | group customer.region : revenue = sum(total))

customer | readings
  per_customer = (filter has(orders | filter total > 100) | group : n = count()),
  per_order    = (join orders | filter orders.total > 100 | group : n = count(orders))
```

- A branch is `name = (<stages>)`: stages without a source, whose input is the pipeline before
  the fork. `()` is the input itself. A fork has 2 to 4 branches, is the program's last stage, and
  cannot appear inside a `let`, a sub-pipeline or another branch. Branch names may not repeat or
  name a table or a binding.
- Each branch is translated and checked exactly as the program with its stages written after the
  shared part would be, so every rule and data check applies per branch; an error in the shared
  part is reported once. `compile` returns one query per branch (`fork.branches`), not `sql`.
- `run` executes every branch in one read-only snapshot, each with its own checks and inside a
  savepoint. A branch whose check fails, or which the server refuses, withholds its own rows only:
  the status is `ok` when every branch ran, `partial` when some did, and otherwise the branches'
  `failed` or `error`. Each branch's result is in `branches`.
- Every reading returns the same columns (names; `int` and `numeric` compare). The first is the
  primary reading. After running, the answers are compared as bags of rows, numbers by value:
  - `agree`: the status is `ok`, the rows are the primary reading's, and a `readings_agree`
    observation says the readings gave the same rows on this data (on this data only);
  - `differ`: the status is `differ`, no rows are chosen, and `readings` gives each reading's
    row count and, for each reading that differs from the primary, how many rows only it has and
    only the primary has, with up to 5 of each. The caller decides: ask, state both, or apply a
    convention it was given;
  - `incomplete`: a reading did not run, so nothing is compared.
- Write `readings` when a question has two reasonable meanings that may give different answers
  (count the customers or their orders; include the rows with no value or not). It does not find
  the ambiguity: the program names the readings.

## What the checker enforces

| Rule | Example that is rejected | Why |
|---|---|---|
| Fan-out | `customer \| join orders \| join items \| group customer.id : n = count()` | a to-many join came first; say `count(distinct orders)` or `count(items)` |
| Fan-out | `... \| group customer.id : s = sum(orders.total)` | the join to `items` repeated each order. `min`, `max` and `distinct` aggregates pass, and so does, where the join says `expect many_to_many`, a group that by the keys holds each repeated row at most once: `series d = ... \| join orders on placed_at < d expect many_to_many \| group d : s = sum(orders.total)` adds up the orders so far for each `d`. A `group` does not make repeated rows single: after `group orders.id, orders.total, items.sku` an order is still there once per item |
| Take | `orders \| take 3`, `filter id in (orders \| take 3 by total desc \| keep id)` | no order, or ties not decided where no check can run |
| Order | `orders \| sort total \| filter ...` | nothing keeps the order |
| Join | `a \| join b on a.x = b.y` when no key proves the cardinality | add `expect many_to_one` (checked) |
| Values | `filter status = 'Shipped'` when the catalog lists the column's (or a json path's) values | candidates are returned; for a json path the values are listed |
| Regroup | `orders \| group customer_id \| group customer_id : n = count()` | the first group left one row per key, so every count is 1 (`regroup_one_row`): aggregate in the first group |
| Json | `filter specs.panel = 'x'`, `specs ->> 'watts'` when `watts` is under `panel` | an object used as one value (`json_not_a_value`), an explicit key path the sample does not hold (`unknown_column`, with the full path) |
| Names | unknown table, column, relationship, function | nearest names are returned |
| Percent | `group : pct = (count() where x) * 1.0 / count()` | named as a percentage (`pct`, `percent`), computed as a fraction: a `/` and no `100` where they make the value, aggregate arguments and `case` results included, but not in a condition (an aggregate's `where`, a `case`'s `when`), which only chooses rows (`percent_fraction`). Also a `keep ... as pct` of such an expression or of a column computed as one. Write `100.0 * (...)`, or name it `share` |
| Identifiers | `group : s = sum(id)`, `avg(account_id)` | the sum or average of a key, a foreign key, or a column named `id` / `..._id` (`aggregate_of_id`): count the rows instead |
| Chasm | `customer \| join orders as o on customer.region = o.status expect many_to_many \| take 1 by o.total desc ties: break(customer.id, o.id)` | the join pairs rows that need not be related, and the `take` picks among the pairs (`chasm_join`), also when the pairs were bound by a `let`; test the other side instead (`customer \| filter has(orders \| filter total > 100) \| take 1 by name ties: break(id)`), or join through a link table. A `group` or `distinct` after the join reduces the pairs and lifts the rule, unless it keeps both sides' keys (`group store.id, s.id`), which leaves a row per pair; a binding's pairs are lifted by any reduction; a counting aggregate there is already a fan-out error |
| `and`/`or` | `filter a and b or c` | an `or` beside an unparenthesized `and` (`and_or`): the error gives both readings, `(a and b) or c` and `a and (b or c)` |

Every diagnostic is JSON with a kind, a source span, a message, candidates and fixes.

**Probes.** Some rules depend on the data. For those the output carries `probes`: SQL
the host runs beside the program. Each returns one row with a count `k` (null probes
also return the row count `n`). If `k > 0` and `on_hit` is `fail`, the answer must not
be used; if `on_hit` is `observe`, a stated policy changed the answer and the host
reports it; `explain` probes are run only after an answer that looks like nothing
matched, and report. A probe marked `optional` that the server refuses or cancels is
skipped (`probe_skipped`) instead of stopping the run. A `partial_day` probe has more to ask,
under `rerun`: with `k > 0` a host may simply not use the answer, or run `each` and `all` to say
which comparison matters (and whether one that leaves rows out does at all), and where the probe is refused or
the program is `unstable`, run `count` and warn. A `take_ties` or `tie_at_cut` probe with
`in_answer` need not run: `in_answer.sql` is the program's query with one row more and a last
column that is 0 on the rows of the answer and, on the row more, 2 if it ties, 3 if it ties but
for the rounding error of floating-point sums, 4 if it ties but has no value in any sort key (only with
the catalog's default), 5 if tied rows are kept but sums of `real` numbers are only so close that they may tie, and 1 if not.
Where there is an `in_answer.keep`, run a probe that compares whole answers (`tie_changes_answer`, or one with a `rerun`) only
after this, and not at all if `keep.probes` has one of its kind and span. With a 2 or a 3 and an `in_answer.keep`, run `keep.probes`, which are probes like any other, and then `keep.sql`: its rows are the
answer, and `keep.message` is reported beside it, whatever `on_hit` says; otherwise a tie does what `on_hit` says.
If the server refuses `in_answer.sql` (the row more may divide by zero), run the probe's own `sql`, and then the program's query.
Without an `sql`, the program's own query returned more than `in_answer.rows` rows if rows
tie. `tie_changes_answer` matters only where the `tie_at_cut` probe of the same `span` found
a tie. `pipette run` does all of it.

| Probe | When |
|---|---|
| `null_effect` (fail) | a nullable operand in a comparison, aggregate, group key or sort key states no policy. Policies: `x ?? d`, `is [not] null` in the same condition, `same`, `nulls: skip`, `nulls: group \| drop`, `nulls: first \| last` |
| `value_elsewhere` (observe) | a text literal compared with `=` or `in` that no row of its column holds, but which is like values of that column or held by another column (above) |
| `value_absent`, `value_range` (explain) | run only after an answer that looks like nothing matched (above). `value_range` finds the column inside `x ?? d` and `cast(x as ...)` |
| `whole_day` (observe) | a `between` or a `<=` whose upper bound is a date that is the first of a month, on a timestamp column: "includes all of 1 February 2025 (3 rows on that day)", with the rows of that day that meet the condition's other `and` parts. Not under a `not`, nor where the range is that one day. In a sub-pipeline or a join's `on` the table's rows of that day are counted |
| `partial_day` (fail) | a `<=` or a `between` that ends on a timestamp computed from `date_trunc`, or from a date and a duration not known to be whole days, wherever it stands (above). The program is run a second time with the whole of that day in, and fails if the answer is another (*Bare dates*, below, says how the two are compared) |
| `all_null` (fail) | carried by a `null_effect` or `null_policy` probe (`all_null` holds its message): the operand is null on all `n` (at least 5) rows that reach it; fails also with `--observe-nulls` |
| `case_null_else` (fail) | a `case` with two or more `when`s whose tests a null makes unknown: rows that match no `when` only because of a null; fails also with `--observe-nulls` |
| `null_policy` (observe) | how many rows a `??` or `nulls:` policy applied to, an inner `join` left out because their link was null (`join keep_left` keeps them), or a group key through a relationship left out because the related row was missing (`nulls: group` keeps them) |
| `take_ties` (fail) | rows tie at the cut of a `take` that states no `ties:` rule |
| `tie_at_cut` | rows tie at a `take` cut: observe for `keep` and `break`, fail for `error` |
| `tie_changes_answer` (fail) | a `take ... ties: break(...)` whose sort keys alone can tie, anywhere in the program (a sub-pipeline's too): does the answer depend on which tied rows `break` takes? Where the answer is the taken rows themselves (only `keep`, `sort` and row-wise `derive` follow the take), the program is run again with `ties: keep` there and the check fails when that adds distinct answer rows (tied rows that print the same pass). Where more rows would change the answer by themselves (an aggregate after the take, a take in a sub-pipeline), it is run again with the tie-break reversed (each `break` column's direction flipped, and its nulls moved to the other end: the other tied rows) and the check fails when the answer differs, so a sum of the sort key over tied rows passes. Up to 5 differing rows are shown. The first fix follows the program's shape: for one row or an aggregate, sort by the column that decides; for a listing of several rows, `ties: keep`. Tied rows that give the same answer pass with the `tie_at_cut` note; a server that refuses or cancels the comparison skips it (`probe_skipped`) |
| `expect_unique`, `expect_not_empty`, `join_cardinality` (fail) | an expectation the keys do not prove |

Probes that rerun the program in another form or look a value up elsewhere
(`tie_changes_answer`, `parent_over_children`, `text_order` on `min`/`max`, `value_elsewhere`,
`value_absent`, `value_range`) are optional: each runs under its own limit,
`--optional-probe-timeout-ms` (default 2000; `0`: the session's limit), and one that the server
refuses or that runs longer is skipped with a `probe_skipped` note on the answer instead of
stopping the run.

`Options::static_nulls` rejects an unacknowledged nullable operand before running,
with no probe.

## SQL checks

`pipette compile --lang sql` and `pipette run --lang sql` read one PostgreSQL query
instead of a program and apply the same checks to it (`pipette::check_sql`,
`pipette::run_sql`), for comparing a model that writes SQL with one that writes
Pipette. The output has the same shape; `sql` is the query unchanged unless an error
refuses it. `run --lang sql` runs the probes and then the query in the same read-only
snapshot; a probe the server refuses, or one that runs longer than
`--probe-timeout-ms` (default 10000; `0`: no limit), is skipped (`probe_skipped`
warning) so that an error in the query is reported by the query; the result's column
types are `unknown`.

Only a query runs: SELECT, WITH, VALUES or TABLE. Any other statement is refused
(`not_a_query`: `COPY`, `SET`, `EXPLAIN`, `CALL`, ...), and so is a query that writes
(`SELECT ... INTO`, a data-modifying `WITH`). Text the parser cannot read runs only if,
after comments and opening parentheses, its first word is one of those four, and the
server, preparing it, describes a statement that returns rows.

Only one statement runs, by three guards: the checker's scan of the text and the
parser's statement count must both be 1 (`multiple_statements`), the server must
prepare the text as one statement before anything runs (the extended protocol refuses
several), and the runner's session is read-only (`SET SESSION CHARACTERISTICS AS
TRANSACTION READ ONLY`, for `run` in both languages), so a `COMMIT` that got past the
others still cannot write. A server that refuses that setting keeps the read-only
snapshot as the last guard.

None of this makes the text safe to run as a privileged role. A read-only transaction
still runs a query's functions: `pg_terminate_backend`, `dblink_exec`, advisory locks,
`lo_export`, and `COPY ... TO PROGRAM` if a guard were ever bypassed. Connect as a
least-privilege role: not a superuser, `SELECT` on the tables it should read and nothing
else, no membership in `pg_signal_backend`, `pg_execute_server_program`,
`pg_write_server_files` or `pg_read_server_files`, and no `dblink`. The probe limit
only tightens a `statement_timeout` already in force, never loosens it.

Precision comes first. What the checker cannot place passes unchecked: a table the
catalog does not know or a schema-qualified one (`archive.customer` may not be the
catalog's `customer`), and every name that could come from it; `LATERAL`; a recursive
CTE; a query the parser does not read (`unchecked` warning). A set operation's branches
are checked, and its own `LIMIT` without `ORDER BY` gets `take_unordered`; ties under
its `ORDER BY` are not checked. A UNION's columns carry no listed values (the right
branch may hold others); EXCEPT and INTERSECT keep the left branch's. A probe inside a correlated subquery is
dropped (it cannot run alone), and a null site inside any expression subquery is a
`null_site` warning, as a sub-pipeline's is.

| Check | Rule |
|---|---|
| `fanout` (error) | `SUM`, `AVG`, `COUNT(col)` over the columns of a table whose rows a join repeats: a join to a table whose foreign key references it, by the catalog's relationships. `COUNT(*)`, `COUNT` of a never-null value and an aggregate of a constant (`SUM(CASE WHEN c THEN 1 ELSE 0 END)`) count the joined rows and are refused only when every table's rows repeat. A product with a value of the repeating table is one value per row of it and passes, `SUM(line.qty * product.cost)`, also from the other side of an outer join. Each part a `SUM` adds up is judged alone, rounded or scaled too (`SUM(ROUND(o.total - l.cost, 2))` is refused), and so is each value a `CASE`, `COALESCE`, `GREATEST` or `LEAST` may give, except 0 and null. A test (`(l.qty > 1)::int`, a boolean column, a cast to boolean) or a function the checker does not know is no such value: `SUM(o.total * (l.qty > 1)::int)` is refused. `MIN`, `MAX` and `DISTINCT` pass, and so does a table aggregated in a subquery before the join. A repeating table is pinned to one row per aggregated row, and passes, when a key or unique set of it is held column by column by a constant (`WHERE` or `ON`), the `GROUP BY`, or a join equality with a table already pinned (starting from the aggregated one): `JOIN items i ON i.order_id = o.id WHERE i.sku = 'A'` with key `(order_id, sku)`. An outer join's `ON` pins only the side it fills with nulls (the right of `LEFT`, the left of `RIGHT`, neither of `FULL`), and its equality pins only that side, from the other: it removes no row of the side it keeps. A `GROUP BY` column pins only if it holds no null (a group holds every row where it is null). `DISTINCT ON (k)` gives one row per `k`, and so does `ROW_NUMBER() OVER (PARTITION BY k ...)` pinned to 1 (`rn = 1`, `rn <= 1`). A select list with a function that may return several rows (`generate_series`, `unnest`, any function the checker does not know as scalar) repeats rows after the window: it drops the keys, unique sets and row numbers of its select |
| `unknown_value` (error, or a warning) | `col = 'lit'`, `<>`, `IN`, `NOT IN`, `CASE col WHEN` with a literal the catalog's listed values do not contain. Only a warning where other rows come through without it, unless a listed value is spelled much like it: beside a listed value in `IN` (`status IN ('paid', 'done')` with no 'paid' row yet), beside `col IS NULL` (if the column may be null) or a listed value in an `OR`, and for `col <> ''`; still an error under `NOT`, in `NOT IN` / `NOT EXISTS` / the right side of `EXCEPT`, and in a test compared with false or 0, where it would leave rows out. Not seen: `LEFT JOIN ... ON ... AND status IN (...) WHERE x.id IS NULL` |
| `null_comparison` (error) | `= NULL`, `<> NULL`, `IN (..., NULL)` |
| `multiple_statements` (error) | more than one statement |
| `not_a_query` (error) | a statement that is not a query, or a query that writes |
| `value_spelling` (fail) | `col = 'lit'`, `<>`, `IN`, `NOT IN` on a text column, in a condition that must hold for a row to stay (not under `OR`, `NOT`, `CASE`): no row has the literal but a case- or space-variant exists. The probe is the compiler's |
| `null_effect` (fail) / `null_policy` (observe) | a nullable column reaches a comparison, `LIKE`, `IN`, `BETWEEN` (in `WHERE`, `ON`, `HAVING`, a select item, a `CASE` condition, or an aggregate's argument, as in a Pipette `derive` or aggregate: "make the comparison unknown"), a `GROUP BY` key, the operand of `SUM`/`AVG`/`COUNT`/`MIN`/`MAX`, or a window's `PARTITION BY` (observe) and `ORDER BY` keys. Fails when rows that the rest of the clause keeps are null there. `COUNT(o.col)` of a column that is null only because `LEFT JOIN o` found no match is not a site: it counts the matched rows, as Pipette's `count(o)` over a kept join does; other aggregates of such columns are, as in Pipette |
| `null_policy` (observe) | `COALESCE(x, d)` (how many rows it filled); an inner join over a nullable link (rows left out) |
| `nulls_first` (fail) | `ORDER BY x DESC` on a nullable `x` with `LIMIT`/`FETCH`, or in a window, with no `NULLS FIRST`/`LAST`: PostgreSQL puts the nulls first. Fails when `x` has nulls, also those of an aggregate that had no value to work on (`SUM(price) - SUM(cost)` of a group with no cost, `(SELECT SUM(o.total) ...)` of a customer with no orders, `STDDEV` of one row), if it is the first key. An earlier key or `PARTITION BY` that tests `x IS NULL` has said where they go |
| `not_in_null` (fail) | `x NOT IN (SELECT y ...)` with a nullable `y` and an uncorrelated subquery: one null makes it select nothing |
| `tie_at_cut` (fail; observe with `WITH TIES`) | `ORDER BY ... LIMIT k` / `FETCH FIRST k` whose keys contain no key of the rows (a table key, the `GROUP BY` keys, `DISTINCT` items): a group of rows tied on them crosses the cut (or the start of the page with `OFFSET`) and the tied rows differ in the select list. Tied rows with the same output do not change the answer, so they pass; Pipette, which decides ties statically, has no such case |
| `take_unordered` (fail) | `LIMIT k` (k > 0) with no `ORDER BY` when more than `k` different rows qualify |
| `window_ties` (fail) | `ROW_NUMBER`, `NTILE`, `LAG`, `LEAD`, `FIRST_VALUE`, `LAST_VALUE`, `NTH_VALUE`, and aggregates with a `ROWS` frame, over an `ORDER BY` that ties within a partition, when the tied rows differ in what the answer shows: for a value function, its argument; otherwise its arguments, the select's other items (other window items included) and, when a `LIMIT` or `DISTINCT ON` picks rows, the `ORDER BY` and `DISTINCT ON` keys that pick them. `RANK`-like functions and the default `RANGE` frame (which takes in tied rows) pass |
| `text_order` (fail) | the answer is ordered (top level, or under `LIMIT`) by a text column whose values are numbers |
| `real_literal` (fail) | `real_col = 1.1` where no row equals it but rows equal it as `numeric` |
| `partial_day` (fail) | a timestamp beside a bare date in `<=`, `=`, `IN` or `BETWEEN`, which SQL reads as midnight, so the rest of the day is left out, where the answer is another with it (below) |
| `integer_division` (warning) | `int / int` |

**Bare dates.** SQL keeps its meaning: `t <= DATE '2025-01-31'` stops at that midnight. `partial_day`
runs the query a second time with every such comparison by whole day, and where the answer is another the
answer as written is withheld. The fix is the corrected condition (`t < DATE '2025-02-01'`), and the way to
say that midnight is meant: `TIMESTAMP '2025-01-31 00:00:00'` or `CAST(d AS timestamp)`. So rows later that day
that an outer filter drops, or that a `MIN` or a `DISTINCT` does not show, withhold nothing, nor does a
column that holds only midnights.

- A date is a `DATE` or quoted literal (`'2025-01-31'`, `'2025/01/31'`, `'Jan 31 2025'`), a date column or
  expression, or one plus or minus an interval, `n * INTERVAL '1 day'` or `make_interval(days => n)`. A
  timestamp computed from `date_trunc`, from a date and an interval column, or that may be a date
  (`COALESCE(valid_to, now())`), is one where it is a midnight at run time, in `<=` and at the end of a
  `BETWEEN` only. `now()` beside a date column (`due_on >= now()`) is asked about as well.
  `t <= date_trunc('day', t)` and `t = CAST(t AS date)`, whether `t` is a midnight, are not.
- Both readings are given where both are likely. After an addition to a stated day (`DATE '2025-01-01' +
  INTERVAL '1 month'`) or a bare `date_trunc` the first fix is `t < ...`, which stops before that day. Where the
  day comes from a column (`billed_on + INTERVAL '30 days'`: something is due) or is the first of a month it is the second.
- **How answers are compared.** As sets of rows with their counts, and by the order where the query orders by
  something it does not show. A `double precision` value may differ by one part in 10^9 and a `real` by one in 10^6, since a
  sum of them depends on the order it is taken in, so a late row that changes such a sum by less is not reported.
  A float made into text is compared as text.
- With several such conditions each is a failure of its own if it matters: leaving it as written, or correcting
  it alone, changes the answer. Where only some of them together do, or there are more than four, they are one failure.
- **Versions.** In `t.at BETWEEN c.valid_from AND c.valid_to` each row's end is often the next one's start, and
  with the whole day in it a row of that day would match both. A row counts as left out there only if it
  matches no other row of that table as written, among those the query's other conditions admit
  (`c.list = 'retail'`). If it does, nothing is said, also where the ranges are meant to overlap.
- `>` and `<>`, which let the later rows in, are not asked about by themselves. In the second run they are by whole
  day too, so that `<= d` beside `> d` still splits the rows, and the fix says so. `t > date_trunc(...)` is that
  moment unless the same one ends a range; under `NOT`, `t <= date_trunc(...)` is by day as well.
- **What it costs.** The query twice, and where the answers differ four more times for each of several conditions,
  each part under the probe limit. Before that a look at the table (`EXISTS`) stops where no row is later that day.
- **When it cannot tell** the answer is returned with a warning, "could not check whether the answer changes", and how
  many rows the condition leaves out: when the second run is refused or takes longer than the probe limit, and when
  the answers differ but might at any rate (`random()`, `TABLESAMPLE` without `REPEATABLE`, `array_agg` or `string_agg`
  with no `ORDER BY`). In a correlated subquery, a window function or `ORDER BY` the rows are not counted.
  Other answers that are not the same from one run to the next (a `LIMIT` whose order ties) can still be withheld for that.
- Not asked: a list with a time of day in it, and `CASE t WHEN d`. A `LATERAL` subquery is not analysed; a
  date literal in one beside a timestamp column gets a warning.

**Acknowledging nulls.** As in Pipette, a policy is stated where the value is used:
`x IS [NOT] NULL` or `IS [NOT] DISTINCT FROM` in the same `WHERE`/`ON`/`HAVING`
condition, select item, or aggregate (its argument or its `FILTER`) acknowledges `x`
there, and in `GROUP BY` a test in `WHERE` or `HAVING` counts. `COALESCE` is a stated
default (`null_policy`, observed). `NULLS FIRST`/`LAST` states the order. A top-level
`WHERE x IS NOT NULL`, a top-level comparison on `x`, or an inner-join equality on `x`
makes `x` not null for the rest of the query, since those rows are gone. Nulls the
query makes itself (`CASE` with no `ELSE`, `NULLIF`, an aggregate, a scalar subquery,
`LAG`) are its own policy, and an expression holding them is not a null site, since a
probe could not tell them from the data's. Only `nulls_first` looks at an aggregate's:
whatever they mean, they are out of place at the top of a descending order (it counts all
the nulls of such a key, those of a `NULLIF` in it too). A derived table's or CTE's null group key
is probed only if its null group can reach the answer: an inner join, the equality of an outer join
that fills that table with nulls, or a `WHERE` comparison on that column outside removes it (through `AS t(a, b)` renames too). `observe_nulls` and `static_nulls` apply as for Pipette.

**An answer that looks like nothing matched** gets the same notes as a program's
(`empty_answer`, `null_answer`, `zero_answer`, `null_column`, `zero_column`), and then the
comparisons that no row of their table meets, each asked of the table alone: `value_absent`
for text ("no row of 'account_journal' meets `name ->> 'en_US' = 'Clearwater Merchant'`;
values like it: 'Clearwater Merchant Account'", or all the values where there are at most
ten), `value_range` for numbers and times ("no row of 'stock_move' meets `quantity < 0`; its
values run from 0.00 to 3900.00"). Asked are `=`, `<`, `<=`, `>`, `>=`, `in`, `between`, `like`
and `ilike` between literals and one table column, or a json field of it, read as it is or
through a cast, `AT TIME ZONE`, `lower`, `upper` or `trim`, wherever they stand (a `FILTER`, a
`CASE`, a join, a subquery), but not under `NOT` or in a `NOT IN` or `NOT EXISTS` subquery. Each
runs under `--optional-probe-timeout-ms`, all of them (a program's too) under three times that,
and a table too large for the values or the range still gets the first half. They only report. Two
conditions that rows meet, but never the same rows, are not named, and neither is a join that
finds nothing.

Differences from Pipette, where SQL differs: ties at a cut are a probe (SQL has no
`ties:` to require); `nulls_first`, `not_in_null` and `take_unordered` are probes for
behaviours Pipette's syntax does not have; an ascending sort is not a null site
(PostgreSQL puts nulls last, as Pipette does); a tie probe looks at the rows around the
cut with a top-N sort rather than numbering every row. Not mirrored: `expect_unique`,
`expect_not_empty` and `join_cardinality` (SQL has no way to state an expectation, and
refusing joins the keys do not prove would refuse most correct SQL), and the name
checks (the server reports an unknown name itself).

**Checked on BIRD Mini-Dev (2026-12-12).** `run --lang sql` over the 495 PostgreSQL gold
queries, with no probe the server refused: the static errors were 9 `fanout` (7 a real
double count, 2 correct only because the data holds one row where the schema allows
many) and 1 `unknown_value` (a literal the column never holds). With `--observe-nulls`,
22 failed: 17 `tie_at_cut`, 3 `take_unordered`, 2 `text_order`, 1 `nulls_first` (one query
failed two), all real on that data. Without it, 117 queries also failed `null_effect`, as Pipette fails
an unstated policy, mostly comparisons in `WHERE` whose dropped nulls the query meant
to drop. Four false-positive classes found there are fixed and tested: an aggregate of
a constant `CASE` counted as the condition's table, nulls from `NULLIF`/no-`ELSE`
counted as the data's, a derived table's null group a join removes, and tied rows with
the same output.

## Not in this version

- Core forms `apply`, `distinct on`, `combine`, `fixpoint`; parameters;
  writes and effect plans; the operator catalog (`latest_per`, `has_all`, ...).
- The MCP tool. Skins, the canonical printer, and the natural-language and
  relational-algebra backends.
- On one PostgreSQL-compatible engine under development (a build of 2026-10-25), `ties: keep` over a sort key that contains a
  sub-pipeline is refused by the server (`FETCH FIRST ... WITH TIES requires the
  iterator executor`). Other `ties: keep` programs ran.
- An aggregate over a parenthesized pipeline with a column.
- Arrays: `array_agg`, `string_agg` and other values that hold a list are refused (the
  checker could neither compare nor check one); return a row per value. PostgreSQL's
  `#>` and `#>>` path operators (write the dotted path).

Differences from design draft 0.4, to settle there:

- Arithmetic on a nullable operand is not itself a null site. The result is nullable,
  and the site is reported where it is compared, aggregated, grouped or sorted.
- `ties:` may be omitted: the answer is withheld where rows really tie and it could show
  (*Ties*, above).
- A null site inside a sub-pipeline (`has(...)`, an aggregate's `where`, an aggregate
  over a relationship) is a warning, not a probe. A check that must fail on the data
  (`ties: error`, `expect ...`, an unproven `on ... expect`) is refused there with
  `unsupported_check`, because no probe can run it yet.
- A program may nest or chain at most 64 levels in one expression (`too_deep`).
- Without the optional `end`, a `case`'s `else` branch extends as far as it can
  (`case when a then 1 else 2 + x` adds `x` to the else branch).
- A null link in an inner `join` is an observation, not a failed check: the join already
  says unmatched rows go. In the first evaluation run the failing form cost a repair
  turn on most joins over a nullable link and never caught a wrong answer.
- `/` of two integers keeps the fraction, unlike SQL's; `div(a, b)` truncates (not in the
  design). An evaluation run lost answers to `count_a / count_b` read as SQL reads it.
- `??` binds tighter than arithmetic: `a + b ?? 0` is `a + (b ?? 0)`.

## How it was checked

`cargo test` pins the generated SQL and the diagnostics. The checks that ask the data
also run against a real server in `tests/live_pg.rs` when `PIPETTE_TEST_PG` holds a
connection string for one where the user may create a schema (a scratch cluster from
`eval/pg_scratch.py start DIR` will do); without it those tests say so and pass. Separately
(2026-12-11), 29 programs on a small fixture were compiled and run on PostgreSQL 17
beside hand-written SQL, and every result matched. An earlier build ran the same 29 on
that engine's 2026-10-25 build: 28 matched, and the other differed only in the order of
two tied rows under `ties: keep`. That comparison is not part of the test suite.

An independent review then found 22 defects, among them silent wrong answers (a bare
name captured from the outer row, an aggregate condition swallowing the rest of a
filter, a constant sort key read as a column position). Each fix has a test under
"found by review" in `tests/compile.rs`. The review's random programs were checked
for SQL errors only, not for wrong answers.

A second review, of the runner, found that the catalog read from a server could be
wrong (same-named foreign keys on two tables, foreign keys across schemas, keys of an
inheritance parent, a `search_path` that pointed at other tables) and that a
timestamp literal's offset was dropped. Those are fixed and were re-run on
PostgreSQL 17; catalog reading, schema selection and the two forms above were also
run on that engine's build. The catalog reader has one unit test and no
test against a live server.

The whole-day rule was checked in `tests/live_pg.rs` against `CAST(t AS date) <op> d` for every
form of the comparison, on moments around each day's ends in three time zones, and every
`where_never_true` proof over a grid of conditions was checked to have no row that meets both.
Stored final programs of past evaluation runs were then replayed with the compiler before and
after it (2026-12-22). Of 31,857 Pipette programs 30 compile differently: 4 wrong answers became
right and 1 right one wrong (its reference answer compares with midnight and is 0, where 49 rows
fall on the day). Of 33,837 SQL queries `partial_day` withheld 2, both wrong, and no right one.
The SQL check was also run on 30,000 generated queries (joins, subqueries, aggregates, windows, unions, limits; in
12,000 of them also version tables and sums of floats under parallel plans) whose whole-day form was written
beside them: none was withheld whose answer the whole day does not change, and every one that passed though it
changes differs only through a condition that lets later rows in (`>`), which is not asked about by itself.

To-one navigation and expressions in per-row aggregates were added because a model
given only the language reference wrote them unprompted in the first evaluation run.
That run (122 questions, a model writing Pipette from the reference alone) also found
three defects that returned wrong rows with no diagnostic: the same table inside and
outside a sub-pipeline compared a row with itself, a relationship path took the wrong
start after a join, and a kept side's null join key failed a check it should not have.
Each has a test under "silent wrong answers found by the evaluation run".
