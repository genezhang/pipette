# Two answers that differ

**Status:** 31 December 2026: **tested and recommended for SQL,** in the order of §2.1: one look where the two answers agree, two where they differ (W1b, §7). `pipette compare` is built; `review.choices` is not. Follows `ask_twice.md`, which was tested on 24 December and not built, and
`coverage_step.md`, the second look at an answer.

## 1. Why now

Ask the same model the same question twice, separately. If the two answers differ, at least one is usually wrong, and the person should know. The mark for
this, set in December: among the answers that get no warning, the share of silently wrong ones is at most 0.60 of the share among all answers (below: the *ratio*), and
at most 15% of the right answers get a warning. In December it missed narrowly.

On 30 December the same mark was set for the answers Pipette gets now, with definitions, checks and
the second look. It was committed before the count, which used saved answers to the 292 questions nobody working on Pipette has read (Qwen4-35B, thinking on, SQL,
two runs at temperature 0). It passed: ratio 0.46, and 7% of the right answers with a warning.

| 581 answers | Answers | Silently wrong |
|---|---|---|
| All | 581 | 87 (15.0%) |
| The two differ: a warning | 88 | 53 (60%) |
| The two agree, or the other attempt failed: no warning | 493 | 34 (6.9%) |

In each of the 44 questions with a warning at least one answer was wrong, and in 35 of them the other was right.

**What this does not show:**

- **Temperature 0.** The two attempts differed because the server's arithmetic is not exactly repeatable when it
  serves two requests at once. It was enough: only 9 of the 292 first queries were the same both times. A server that repeats itself
  exactly would give the same answer twice, and there would never be a warning. So the attempts have to be sampled (§3), as is normal outside benchmarks, and that is not what was
  tested. December's test did sample (temperature 0.6), on other questions and without the second look, and gave 0.65 for Pipette and 0.70 for SQL.
- One model, one database, SQL only.
- On the 158 practice questions the ratio is 0.74, or 0.59 *in content*, where an answer with only a wrong label or order counts as right.

## 2. The second look only where the first answers differ

The count above gives every answer its second look, then compares. That is four long replies a question. Comparing the first
answers, and looking again only where they differ, keeps most of the gain. Counted afterwards on the same saved runs, so this is a finding and not a test:

| SQL | Silently wrong among answers without a warning | Right answers with a warning | Model time a question |
|---|---|---|---|
| **292 unread questions** | | | |
| One answer and its second look (`--review` today; never a warning) | 15.0% | | 253 s |
| Two answers, a second look at both | 6.9% | 7.1% | 505 s |
| Two answers, a second look only where they differ (24% of questions) | **8.6%** | 6.6% | **313 s** |
| **158 practice questions** | | | |
| One answer and its second look | 19.0% | | 160 s |
| Two answers, a second look at both | 14.0% | 6.6% | 321 s |
| Two answers, a second look only where they differ (19%) | 14.6% | 6.3% | 151 s |

So in SQL it costs about as much model time as the second look does today, up to a quarter more. **The wait** is another matter, since both attempts run at once. On the unread questions:

| | Median wait |
|---|---|
| First answer, unchecked | 51 s |
| The two agree (75% of questions): done | 52 s |
| Today: one answer and its second look | 166 s |
| The two differ or one failed (25%): both looked at | 400 s |

This is Qwen4-35B on one small machine, and nearly all of it is the model thinking: a query itself takes 0.06 s on the practice databases (median). A host should not make the person wait for the end. It can show the first answer as soon as it is there, marked "being checked",
and then remove the mark, or show the second answer beside it.

After the looks, 41 of the 292 questions still have a warning, and in 32 of these one of the two answers is right.

**Pipette programs are different.** On the practice questions this order leaves 20.7% silently wrong without a warning, worse than one answer with
its second look (18.4%), because both attempts more often make the same mistake at first. A look at both gives 12.3%, for twice the time. So this note proposes SQL first.

**The other language as the second attempt** is not clearly better or worse. On the practice questions, an SQL answer checked by a Pipette answer has ratio 0.57 and one checked
by SQL 0.74; in content it is 0.66 against 0.59, with more right answers warned about (14% against 9%). On 77 newer questions it is 0.69. It also
needs two sets of instructions. Left out for now.

### 2.1 What the test at the model's own settings showed

The counts above are from runs at temperature 0. On 31 December the same steps were tested with the recommended settings, on the 158 practice questions and 77 newer ones (§7): the shortcut gained much less. Both attempts can share a misreading, and
the second look finds many of these. Of the 47 wrong answers that got no warning, 42 were from pairs that agreed at once, and in 18 of these the answer's own second look would have given a right one.

So the look should not be left out where the two agree. **One look is enough there.** Wrong in content among answers without a warning, counted afterwards on both sets of runs (a finding then; §7 has the test):

| SQL | 235 questions, recommended settings | 292 unread questions, temperature 0 |
|---|---|---|
| One answer and its look, as today | 13.6% | 15.0% |
| Look only where the two differ (tested) | 12.2% | 8.4% |
| **One look where they agree, two where they differ** | **7.8%** | **7.4%** |
| A look at both, always | 6.6% | 6.9% |
| Right answers with a warning, this order | 12.3% | 6.5% |
| Median wait: today / this order | 128 s / 134 s | 171 s / 191 s |
| Model time a question: today / this order | 165 s / 257 s | 256 s / 410 s |

(The times here include every reply that mended a query, so they are a little higher than in §2.) The proposed order always shows the same answer as today and adds the warning. For the 235 questions the ratio to today is 0.57, with chance 0.39 to 0.73 (95%); for the tested one 0.89, 0.64 to 1.17. It costs about 60% more model time than today and hardly a longer wait, since the two attempts run at once. The first answer can still be shown at once, marked "being checked".

## 3. What the host does

These are the steps that passed (W1b, §7).

Pipette calls no model, so the host asks twice, as it does the second look (README, *Checking the answer against the question*).

1. **Ask twice, separately.** The same instructions and question in two conversations; the second does not see the first. Both use the
   settings the model's makers recommend (for Qwen4-35B temperature 1.0, top_p 0.95, top_k 20), not temperature 0, which makes a second attempt nearly a copy. Each runs with all checks, mends a refused query, and gets the
   README's "nothing matched" note where it applies, as today. The runs above used `--observe-nulls --probe-timeout-ms 30000`.
2. **Compare** the two results with `pipette compare` (§4).
3. **The same:** give the first attempt's answer its second look and show the answer after that look, by the README's rules. There is no warning, whatever the look changes. (W1 left this look out, and that is where it lost: §2.1.)
4. **They differ, cannot be compared in full, or one attempt failed:** give each answer that ran its second look, in its own conversation, by the README's rules. If both ran, compare again.
5. **Tell the person:**

| | |
|---|---|
| The same, at once or after the looks | the first attempt's answer after its look. If its look changed it, failed or did not finish, the README's words for that |
| Still different | both answers, neither marked as the right one (§5) |
| Not comparable in full | both, with "too long to compare in full" |
| Only one attempt gave an answer | that answer, with "a second attempt gave no answer to compare with" |
| Neither did | as today when the one attempt fails |

Never "confirmed" or "verified" because two attempts agree. In W1b about 1 in 20 answers without a warning was still wrong in content, mostly the same mistake made twice. Checks, definitions and `choices` are for those.

## 4. `pipette compare`

```
pipette compare first.json second.json
```

Two outputs of `pipette run` in, one JSON out; also a library function on two `RunOutput`s. It runs no query, so it costs the
database nothing, and it takes results from programs and from SQL alike.

**The same answer** means the same rows, by the rules of the test (`eval/newq/score.py` and `twice_test.py`, on the branch `eval/new-questions`):

- rows in any order, and columns in any order; column names do not count;
- numbers equal to within half a unit of the last decimal of the column that shows fewer (11.8 and 11.83), at most 0.05, or to one part in a million; a column of whole numbers is not taken as rounded, so 12 is 12.00 but not 11.83, and two such columns must be equal;
- an empty cell and 0 the same; a date and its midnight, or a month and its first day, the same; `t` and `yes` the same; text without regard to case or runs of spaces.

Some rules are stricter than in the test, because outside it the difference could matter: the test takes whole numbers within one part in a million, which may be keys, as equal; it judges the decimals cell by cell, so a value that happens to end in 0 is taken as rounded; it reads `Q1` as 1, so `FY24 Q1` is
the same as `FY25 Q1`; it reads `01234` as a number; it ignores fractions of a second and time zones. Here a zone is ignored only if one of the two does not show it. The one renamed place of the test data is dropped.

Lenient on purpose. On the practice answers, comparing values exactly found no more of the SQL answers wrong in content and warned about more right ones (9.3% against 8.7%); for
Pipette programs it found 19 instead of 17 and warned about 11.9% against 7.6%. A different label does count as a difference, since one of the two may be wrong. The order of rows does not, so a wrong order gets no warning:
counting it would have doubled the warnings about right SQL answers.

**Three verdicts:** `same`, `differ` and `not_compared`. The last is for two answers with equal `row_count` of which either is truncated, whether the rows they hold agree or not, since
unsorted answers may hold different parts of the same result. It is also for two that would take more than about a second to compare. Different row counts are `differ`. Hosts should give both runs a high `--max-rows`. An answer that is not `ok` is an error of the call, and a `fork` or
`readings` that differ cannot be compared.

**What differs** is mostly not whole rows. In 29 of the 38 practice pairs that differ (both languages), the two answers have as many rows and agree in at least one column. So the output
names the columns:

```json
{ "verdict": "differ",
  "rows": [10, 10],
  "same_columns": ["shop", "orders"],
  "differ_columns": [
    { "first": "discount_share", "second": "discount_pct", "rows": 10,
      "examples": [ { "row": ["Northside Books", "14"], "first": "12.4", "second": "11.8" } ] } ],
  "only_first_columns": [], "only_second_columns": [],
  "text": "..." }
```

Columns are paired by name, the rest where they hold the same values, or the most values in common, or by position; and only numbers with numbers. If the shared columns identify each row in both answers, rows are
paired by them and up to 5 differing cells are shown a column. Otherwise, also when every column holds the same values but in other rows, the output has what `readings` has: how many rows only one answer has, and up
to 5 of each.

**Test of the build:** on 1,438 saved pairs of answers (practice, the newer questions and, as counts only, the unread ones) the Rust comparison gives the verdict of `twice_test.py` on all but two: the saved files
hold only part of one answer's rows, and in the other a total is 2377.79 in one answer and 2377.80 in the other, which the test took for rounding.

**One snapshot.** Two runs see the data at two moments, so a table that changes in between can make right answers differ. That gives a needless
warning, and is very unlikely to hide one. A host that minds runs on a copy or repeats the comparison.

## 5. What the person sees

> **Two attempts gave different answers.** They agree on the ten shops and the number of orders, and differ in the discount share.
>
> | Shop | A | B |
> |---|---|---|
> | Northside Books | 12.4% | 11.8% |
>
> A divides by the list price of everything ordered. B leaves out lines that were later cancelled.
> **Did you mean the discount on everything ordered, or only on what was not cancelled?**

- The first part, the counts and the table, comes from `compare` and not from a model.
- **The last part is a model's.** `text` is a request for it, sent in the first attempt's conversation, which has the question and the schema: both queries, what differs, and the task to say in the words of the question what each takes
  into account that the other does not, and to ask the person which was meant. It says not to choose, and to say so where one simply left out something the question states. How good these
  sentences are is untested. A host without this step shows the two queries.
- The person picks A, B or neither. A choice about what a word means can become a definition or a `choices` entry, with their consent (`fork_and_save.md` §4.5).

**How this relates to `readings`:** there the model sees that the question is ambiguous and writes both meanings into one program. Here nobody saw it, and it shows only because two attempts
took it differently. The person gets the same kind of question either way.

## 6. Cost on a warehouse

Apart from the checks' own queries and refused queries that are mended, the database runs two queries a question instead of one, and up to four where the answers differ (with today's second look: up to two).

- **Compare the queries first.** `pipette compare --queries` says, before the second query runs, whether the two are the same one. If so, one of them is enough. It takes milliseconds, and it does not shorten the wait, which is the model's.
  - *The same text*, apart from spaces, comments and the case of names and keywords. Everything else is unknown, never "different". Of the 128 practice pairs that gave the same rows, 5 are the same text.
  - *Not the same plan.* A first version also took two queries as one if `EXPLAIN (VERBOSE)` was the same and the parts that a plan leaves out (limits, `VALUES`, window frames, names of views) were the same too. It recognised
    12 pairs, and was never wrong on them. The review then found ordinary pairs with one plan and different answers: a sort column that is also shown or not, the final `SELECT` from another `WITH` part, two aliases
    swapped in a subquery. A check that spares a query must not be wrong, and 7 more pairs in 128 are not worth it.
  - Whether two SQL queries are equivalent cannot be decided in general.
- **Then a small copy of the database,** where there is one. Two queries that give different rows on the copy are not the same query, and the large tables are not touched. Measured on the 158 practice pairs,
  with copies that keep a share of the large tables' rows and what belongs to them (a finding and not a test):

  | Copy: share of the rows it starts from | Of the 30 pairs that differ: also on the copy | Both empty there | Of the 128 that agree: differ on the copy | Both empty there, or an error |
  |---|---|---|---|---|
  | 1 in 5 | 27 | 2 | 3 | 4 |
  | 1 in 25 | 25 | 4 | 5 | 8 |
  | 1 in 100 | 22 | 6 | 7 | 18 |

  A warning from the 1-in-5 copy alone would have been nearly as good as one from the full data (ratio in content 0.38 against 0.35, first answers). Pairs that agree on the full data and differ on the copy are not
  simply false: the queries do differ, and today's data hides it. Where both return nothing the copy says nothing, and the queries have to run in full. These databases are small, and the 1-in-100 copy
  still holds a fifth of the large tables' rows in the larger of them, so whether this holds on a real warehouse is open.
- With the time budget of `fork_and_save.md` §4.2, when it is built: the attempts then run one after the other, and the second gets half of what remains, and one that does not finish
  counts as "a second attempt gave no answer".
- **Not a sample taken in the query** (§4.3 there): it cuts the links between tables, and most queries here fall outside the forms for which it can be trusted. In a copy the rows still belong together.
- The order for an expensive database: the first query in full; are the two the same query; do they differ on the copy; and only then, if the answer matters enough, the second in full. A host can also ask the person first.

## 7. How we will know it works

**W1, before the README recommends it.** Does the warning work at the model's own settings? SQL, Qwen4-35B, the 158 practice questions and the 77 newer ones, two new runs with temperature 1.0, top_p 0.95 and top_k 20: 470 answers, each with
its second look, so that one answer with its look can be counted on the same runs. The rule was committed before the run (`eval/newq/SAMPLED.md`, branch `eval/new-questions`). Wrong means wrong in content.

| Word | Share silently wrong among answers without a warning | Right answers with a warning |
|---|---|---|
| **works** | at most 0.75 of today's (one answer and its look) | at most 15% |
| **undecided:** no recommendation before a test on other questions | more than that, but less than today's | at most 15% |
| **does not work** | today's or more | or more than 15% |

The comparison is with today and not with the ratio of §1, because answers shown without a look are a little worse than today's, and a ratio to them
could pass while the result got worse. The two saved practice runs at temperature 0 would give 5.7% where today's is 8.5% (0.67), on 16 wrong answers, so chance matters and the middle row is needed.
Reported beside it: whether single answers are better or worse than at temperature 0.

If it does not work, `compare` stays as a tool, and the README says what was found and recommends nothing.

**Result, 31 December 2026: undecided.** Without a warning 12.2% wrong in content, today 13.6% (ratio 0.89; at most 0.75 was needed); right answers with a warning 12.9%. The practice questions gave 0.70, the 77 newer ones 1.09. Single answers were neither clearly
better nor worse than at temperature 0. Details in `eval/newq/SAMPLED.md`.

**W1b, 31 December 2026: works.** The order of §2.1 at the recommended settings, with the same rule, on 146 of the 292 unread questions, picked by a hash. Two runs, 292 answers; the questions stay unread, and only counts were printed (`eval/newq/ONE_LOOK.md`, branch `eval/new-questions`).

| 146 unread questions, SQL | Wrong in content among answers without a warning | Ratio to today (95% by chance) | Right answers with a warning |
|---|---|---|---|
| One answer and its look, as today | 12.1% | | |
| **One look where they agree, two where they differ** | **4.8%** | **0.39** (0.16 to 0.61) | 5.9% |
| Look only where they differ (the steps of W1) | 5.6% | 0.46 (0.19 to 0.73) | 6.0% |
| A look at both, always | 4.0% | 0.33 (0.09 to 0.55) | 6.7% |

- At most 0.75 and 15% were needed. Counting wrong labels too, 13.5% goes to 6.0%.
- After the looks, two answers differ in 21 questions. In 17 of them one is right, in 4 neither is. So showing both and letting the person choose is worth it.
- Median wait 210 s, today 175 s; where they differ 325 s. Model time a question 406 s, today 250 s.
- The steps of W1 would have passed here too. They failed on the newer practice questions, where both attempts shared more misreadings; the look where they agree guards against that.
- **Limits:** one model, one database, SQL only. The 146 are part of the 292 whose saved answers had shown the same gain at temperature 0, so the questions are not new to this idea; the answers are.

**Later, each with its own mark:**

- **W2, may the model choose?** Shown both queries and what differs, does it pick the right one? In 32 of the 41 questions that keep a warning, one is right. If it picks well, a warning could
  become an answer. Until then no host should let a model remove a warning.
- **W3, Pipette programs** with a look at both, on unread questions.
- **W4,** other models.

## 8. Decisions

Agreed on 30 December 2026:

1. **SQL first,** with the second look only where the two first answers differ.
2. **Show both and choose neither,** with the question to the person of §5.
3. **Build `pipette compare`** on two saved outputs, with the comparison of the two queries before the second runs as an option (§6).
4. **Run W1 before the README recommends asking twice,** with the model's recommended settings for both attempts instead of temperature 0.
