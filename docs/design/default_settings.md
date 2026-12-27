# Default settings: say it once

Status: approved 26 December 2026 (§6). Built: the tie rule of §3, with the tie looked for in the answer's own query and the catalog's default
`ties: keep`, and `form` (printed as "How answers are written, unless the question says otherwise").

A company settles some things once: a "top 5" with a tie for fifth place shows six, amounts have two decimals, a month is written
2026-05. Today every question or every program has to say so again. This note puts such choices in the catalog as defaults that a
program can override. It also proposes to ask for a tie rule only when rows really tie.

## 1. What it costs today

Pipette refuses `take 5 by revenue desc` when rows *could* tie, until the program says what to do. We looked at Qwen4-35B's saved Pipette
runs on the 158 practice questions, two runs with definitions in the catalog and two without:

| | Without definitions | With definitions |
|---|---|---|
| Questions with a refusal for a missing tie rule, per run | 31, 26 | 14, 20 |
| Programs refused for that and nothing else, both runs | 32 of 57 | 26 of 34 |

We added `ties: keep` to the 91 programs (the first such refusal of each question) and ran them with today's compiler. 60 gave an answer; the others
have further errors, or failed in the database.

- **A tie at the cut happened in 3 of the 60.** The other 57 refusals were about something that was not in the data.
- **Accuracy stays the same.** 38 of the 60 were right, and the runs themselves ended right on 38 of these 60. Three answers were gained, three lost.
- **An attempt is saved.** The one after such a refusal took 22 seconds at the median, 54 on average.

The three real ties:

- Two are the same question, "what is the highest number in a day?", written as `sort n desc | take 1 | keep n`. With `ties: keep` it gave
  the number nine times. The tie does not matter there (§3, rule 2).
- One asks for ten rows and got eleven. The program had rounded the ratio before ranking, so the tie was its own doing.

**Models mostly write `break`:** 107 times against 3 for `keep` in the runs with definitions, 92 against 5 without. The first example in our prompt uses
`break`, which may be why. It is safe, because the check `tie_changes_answer` withholds the answer if other tied rows would change it, but it costs one more attempt then.

## 2. What goes in the catalog

```json
{"defaults": {
   "ties": "keep",
   "form": [
     "Amounts have two decimals, percentages one. Rank and compare before rounding.",
     "Write a month as 2026-05 and a quarter as 2026 Q2.",
     "List products without sales only if the question asks for all products."
   ]}}
```

| Field | Values | Who acts on it |
|---|---|---|
| `ties` | `keep` | the compiler. Without it, a real tie is asked about (§3) |
| `form` | sentences | the model; `describe` prints them under "How answers are written, unless the question says otherwise" |

All of it is optional.

- **Empty values in a sort need no setting.** Pipette already puts them last in both directions, and `nulls: first` overrides it. A default of `first` would
  bring back the trap this removed: a "top 5" made of rows without a value. What a setting could spare is one attempt in strict mode, where a sort key that has
  empty values must state its choice. Our runs use the lenient mode, which only notes it, so we have no number for that.
- **`break` cannot be a default.** Which columns break a tie differs from table to table.
- **Rounding is a sentence for now.** It depends on whether a number is money, a share or a count, which the catalog does not know yet
  (`column_facts.md` plans units).
- **Showing items without activity, and counting an empty value as 0, are not settings.** The first is a different join. The second changes sums and
  averages, so each program decides.

## 3. The tie rule

In this order:

1. **A stated rule is followed,** as today.
2. **No rule is needed where a tie cannot show:** every column that any stage after the `take` reads or returns is one of the `take`'s own sort
   keys, as a plain column. Tied rows then look the same, so `take n` takes exactly n and says nothing. That holds only for types whose equal values say the same: not for
   intervals, json, unknown types or text whose collation is not deterministic, nor for numbers turned into text (1.0 and 1.00). Reading matters as much as returning: in `take 5 by n desc | filter
   customer_id < 150 | keep n` the answer depends on which tied customers were taken.
3. **Nothing stated: the data decides.** If no rows tie at the cut, the answer is shown. This replaces today's refusal before running, with or without a default,
   wherever a tie can be looked for: in the main pipeline, a `let`, a join's right side, a branch of `fork` or `readings`. **Inside `in (...)`, `has` and `scalar` it cannot
   be yet,** so there the refusal stays. How to look without paying for the query twice is below.
4. **Rows do tie, and the catalog says `ties: keep`:** all tied rows are shown, with a note: `6 rows instead of 5: rows tie at the cut (default ties:
   keep)`. Only if the taken rows are the answer: the `take` is in the program's main pipeline, and after it come only `keep`, `sort` and a `derive`
   that looks at one row at a time. No default is used
   - before a `group`, a `join`, a `filter`, another `take`, a window (`sum(n) over ()`) or `scalar`, where one more row changes something else;
   - in a `let` or a branch of `fork` or `readings`;
   - if the tied rows have no value in *any* sort key. `take 40 by ended_on desc` would otherwise return every row without a date;
   - if a sort key is rounded or made of a rounded value, since the rounding may have made the tie.

   The program's other checks run for the tied rows too, before they are shown: a null, for example, may be in one of them only.
5. **Rows do tie, and none of that applies:** the answer is withheld with today's three suggestions. If a sort key is rounded, the message says so first.

### Finding a tie without running the query twice

Whether rows tie is only known once they are ranked, and ranking is most of the work. Today's check for `ties: error` and `ties: keep` is a query of its own that ranks everything again, so
it can cost more than the answer. It must not become the normal case. Top 10 of three million rows in PostgreSQL, no index, warm cache:

| | Time |
|---|---|
| the answer alone, `LIMIT 10` | 0.34 to 0.49 s |
| **one row more, `LIMIT 11`** | **0.31 to 0.33 s** |
| all tied rows, `FETCH FIRST 10 ROWS WITH TIES` | 0.97 to 1.01 s |
| today's separate check, on top of the answer | 1.54 to 1.64 s |

`WITH TIES` is slower because PostgreSQL then sorts all rows, instead of keeping the best few. With an index on the sort key it reads only a few rows. For totals per group the
methods took about the same time, since adding up is the work, but the separate check still does it twice.

So:

- **The `take` is the last step that chooses rows** (after it only `keep`, `sort` and a row-wise `derive`): the answer's own query reads one row more, with the sort keys. If rows n and n+1
  differ in a sort key, there is no tie, the extra row is dropped, and nothing was run twice. Only on a real tie, and only with `keep`, the query runs again to fetch all tied rows.
- **Something follows that adds up, joins or filters:** a separate check is needed. It reads n+1 rows instead of ranking all of them, but repeats the work before the `take`. It
  is still cheaper than a refusal as long as that work takes less than the model's next attempt (22 seconds at the median). It runs under a time limit.
- **A stated `keep`** reads one row more first as well, where the `take` comes last, and fetches all tied rows only on a tie.
- **A stated `break`** on columns that identify a row runs today's check only to add a note. That is not worth a second run, so it goes, except where `tie_changes_answer` needs it.

**If a separate check cannot finish** (it timed out), the answer is withheld as today, and the message asks for a tie rule. An expensive query then costs an attempt, never a silent tie.

**If nobody runs the check:** `compile --sql` only prints SQL. A program with an unstated rule is still refused there, because no one would look at the data.

**This changes a principle.** P5 in `pipette.md` says a silent default "becomes a required argument" and names ties first. With rule 3 the argument is required only when rows
tie. The aim of P5 is kept, since a tie that changes the answer is never passed over in silence. Nulls went the same way, from a refusal in advance to a check on the data, because the check is
exact and the refusal was mostly noise. To be updated with it: P5 and T1 in `pipette.md`, "`ties` has no default" in its §6, and the table of refusals in the README. The cost: a program that
runs today can be stopped tomorrow, when two rows tie.

**What the default costs.** If the question says "exactly ten" and the model does not, the answer has eleven rows and a note.

**Floating-point sums** that ought to be equal can differ in the last digits, and which is larger depends on the order the rows were added up in. With nothing stated, or `error`, the check counts them as
tied where a sum or average is part of the sort key, and advises adding exact numbers up. `keep`, stated or by default, returns such rows as tied where the taken rows are the answer, if they differ by no
more than 1 part in 10^12. Sums of `real` numbers are off by more, but a margin that wide would return rows that really differ, so there a stated `keep` only notes it, and the default asks. `WITH TIES` compares
exactly, so there the tied rows are found with a window. A stated `break`, and a `keep` that another stage follows, still compare exactly.

## 4. When the model writes SQL

The compiler does not change SQL text, so a default cannot be applied to it.

- `describe --lang sql` gives `form` as it is, and `ties` as a sentence with its SQL: `FETCH FIRST 5 ROWS WITH TIES`.
- The check `tie_at_cut` already works on the data. It would name the company's rule in its advice. What it refuses stays the same.

## 5. How we will know

1. **Before any model runs:** replay the saved programs, and those of the reviewers. No answer that is right today may become wrong, and the question of §1
   must give its number once.
2. **With Qwen4,** the 158 practice questions, two runs before and two after: attempts per question, refusals for ties, right and silently wrong answers.
   We expect fewer attempts and the same accuracy. If silent errors go up, the refusal comes back.

Order: rules 2 and 3, then `ties` in the catalog with rule 4, then `form`. A check inside `scalar` and `in (...)` comes later: some of the replayed programs have
their `take` there.

## 6. Decisions

The user agreed to all four on 26 December 2026, and asked how a tie is found without an expensive extra query. The part on that in §3 is the answer.

1. **Ask for a tie rule only when rows really tie (rule 3)?** Proposed: yes. This brings most of the gain, and no one has to set anything.
2. **Recommend `keep` as the company default?** Proposed: yes. It hides nothing and explains the extra row. A catalog has none until someone sets it.
3. **No setting for empty values?** Proposed: yes, for the reason in §2.
4. **Rounding and similar as sentences first?** Proposed: yes, and enforced rounding once columns have units.
