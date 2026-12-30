# The coverage step: check the answer against the question

Status: agreed, 26 December 2026. `--review` (§3) and the README's rules for hosts (§4) are built; tests V1, V2 and C1b are done (§7), V3 is not. §8 has the decisions.
A plain "is the query right?" is close to the list: 55 silent errors against 60 on the practice questions (V1), 97 against 87 on the closed ones (C1b). `--review` sends the plain text for Pipette
programs, for which it was tested (V2), and the list for SQL.

Pipette's checks find what is wrong with a query whatever the question was: a join that repeats amounts, a value no row has. They cannot know that the question said "resellers only" and the query does not.
The model that wrote the query can. So after an answer has passed the checks, the model gets it back with one request: list every requirement of the question, name the part of the query that meets each one, and
mend what is missing.

Words used here: an answer is **silently wrong** if the query ran and nothing warned that its result is wrong. The **practice questions** (158) may be used to try things out. The **closed questions** (292) had not
been read by anyone working on Pipette, and the test on them was fixed beforehand. The **host** is whatever calls Pipette and the model: a script, an application, an agent.

## 1. What is known

Qwen4-35B with thinking on, writing SQL. Every version continues from the same first answer. Two runs each. (`docs/design/new_questions.md` and `eval/prompts/coverage.md`, both on the branch `eval/new-questions`.)

| | Answers | Silently wrong: no step | checks and coverage | Right: no step | checks and coverage |
|---|---|---|---|---|---|
| Practice questions | 316 | 76 | 60 | 240 | 256 |
| Closed questions | 584 | 131 | 87 | 451 | 494 |

The checks alone account for a handful of these. On the closed questions 42 have fewer silent errors with both steps and 2 have more.

**Compared with asking twice,** which we did not build (`ask_twice.md`): there, silent errors among the answers shown had to fall to 60% and did not. Here they fall to 66% on the closed questions and 79% on the
practice questions, so this step is not stronger. The difference is that it mends answers, and that it hides none.

**What the 897 replies did,** both sets together (three first answers had failed and got no step). These counts were made after the results were known: they describe, they do not prove.

| | Replies | Silent error mended | Right answer broken | Silently wrong at the end |
|---|---|---|---|---|
| Query not changed | 553 | – | – | 64 (12%) |
| Query changed, same rows | 233 | – | – | 51 (22%) |
| Query changed, other rows | 89 | 55 | 2 | 21 (24%) |
| No verdict: the reply ran into its length limit | 21 | – | – | 11 |
| Changed, but refused by the checks twice | 1 | – | – | 0 |

- **Whether the rows changed tells most.** Where they did, 55 of 89 answers were mended. Where they did not, the change was another way to write the same thing.
- **Most mended answers had a fault marked** (48 of 55 had MISSING or WRONG in the list). But a marked fault is often a false alarm: of 115 replies with one, 44 answers had been right already and stayed right.
- **The model often skips the list.** Of the 207 changes with no fault marked, 182 replies had nothing before the new query. (The model's thinking is not in the reply.)
- **"No change" is no guarantee:** about 1 in 8 of those answers is silently wrong.

**Not known:** whether it works for other models, agents or short questions. (Whether the list matters, and Pipette programs: §7.) The test ran with `--observe-nulls` and a time limit of 30 seconds for the
checks' own queries. The closed test used one database, long
questions that state every condition, and references that were written and rechecked by one family of models.

## 2. Who does what

Pipette calls no models, and that stays so. It has the answer and the wording; the host has the question and the model.

| Pipette | The host |
|---|---|
| runs the query and its checks | asks the model for the query |
| adds the request to an answer that passed | sends it in the same conversation, where the model still has the question, the schema and the definitions |
| runs a changed query with all its checks | decides which answer stands |

## 3. What Pipette adds

**One option, `pipette run --review`,** for both languages. The result of a good answer then has one more field:

```json
{ "status": "ok", "rows": [ ... ], "review": { "text": "Your query runs. Before its answer is used, check it against the question. ..." } }
```

- `text` is the tested prompt with the number of rows and the first 8 of them filled in, each cell cut at 60 characters. For Pipette programs it is the plain text of §7, as V2
  tested it; until 27 December 2026 it was the list, which was never tested for them. The version for `--review-rows 0` is untested.
- **No `review`** where the answer is withheld, rejected or in error (the model has something to mend already), and for `fork` and `readings`, also when the readings agree.
- **An answer that looks as if nothing matched has one too,** but its note comes first (§4). These are the notes `empty_answer`, `null_answer`, `zero_answer`, `null_column`, `zero_column` and `value_elsewhere`.
- The library has the same as `review_text(&RunOutput, sql, rows) -> Option<String>`.
- A line break in a cell or a column name becomes a space, so that a row stays on its line. The SQL tests left it in; V2 did so only in column names.

**`--review-rows N`** changes how many rows are in the text. With `0` it gives their number and the column names, and leaves out the request to look at them. **This alone does not keep data from a model:** the result
still has `rows`, and notes may quote stored values, so a host with that need must send only `review.text`. Fewer rows than 8 have not been tested. Cells are data, and a text in one may read like an instruction. The
README says so to hosts; the prompt is left as it was tested.

## 4. What the host does

**First, the note that nothing matched,** if the answer has one: the host sends it to the model, once. The model corrects the query or keeps it. The answer that comes out of this is the *first answer* below, and its
`review.text` is sent next, in the same conversation. That is the order of the test.

**Then the reply to the review.** The README gets this table. It is one round, not a loop; a second has not been tested.

| The reply, first match | Then |
|---|---|
| was cut off by a length limit | the first answer stands, and the check did not finish |
| has a line that says only NO CHANGE, inside or outside a code block (`*`, backticks and a full stop do not count) | the first answer stands |
| has a code block | the last one is the new query. Run it with all checks. A good answer becomes the answer. If it is refused, the model may mend it once; if that is refused too, or the second reply has no query, the first answer stands and the correction failed |
| anything else | the first answer stands, and the check did not finish |

A Pipette program that comes back with `fork`, or with `readings` that differ or could not all run, does not replace the first answer either. In
that case, and where the new query's answer is empty (below), the correction failed too.

**A new query with another number of columns than the first answer** is asked about once: is it the answer, or does it only look something up? The agreed
rule was simpler, that such a query never replaces the answer. In the practice runs V1 and V2 this occurred four times, all in V2, and that rule would keep two right answers and undo the
one real correction (`inventory-08`, where a column nobody asked for was dropped). Asked, the model kept both right answers, sent the real correction again, and
answered the fourth with another wrong program. It takes one more reply, in 4 of 316 answers. Four cases show that it can work, not how often; and a lookup with
as many columns as the answer (`accounting-04`, SQL with the list) is not caught. The words are in the README; the test is `eval/newq/lookup_test.py` on the branch `eval/v2-review`.

**Two differences from the test**

- 59 replies had both a query and NO CHANGE, nearly all on a line of its own, and the test ran the query. None of the 59 mended anything and one broke a right answer. So here NO CHANGE wins.
- A new query that returns no rows, or one row of nulls, does not replace an answer that had more. This is a precaution: the case did not occur in the test.

**What the person is told** depends on the rows, not on what the model says it did. "The same rows" means the rows returned, in the same order, and the same row count.

| | |
|---|---|
| Not changed, or the same rows | nothing |
| Other rows | the new answer, with "Changed after a check against the question", and the first one kept where the person can see it. Not "corrected": 34 of 89 were not mended |
| The correction failed | the first answer, with "A check questioned this answer, but the corrected query gave no usable one" |
| The check did not finish | the first answer, with a note that the check did not finish |

Never "verified".

## 5. Agents

An agent that calls Pipette as a tool cannot be given this text as it is. The text asks for a reply that ends in NO CHANGE or in a query, and an agent might show just that to the person. Pipette also cannot tell
which of an agent's queries is the answer and which only looks something up. That mistake occurred in the test itself: the one right answer broken on the practice questions was a lookup of account names that was
taken for the answer. V2 broke two more in the same way (§7).

So an agent needs its own text ("if something is missing, call the tool again with the corrected query; otherwise answer") and must say which query is its answer. Neither is tested. This is a later step, with its own
test, and it is not switched on by default anywhere before that.

## 6. Not built, and why

- **Refusing a change that marks no fault.** It would have saved 2 right answers and lost 7 mended ones. (About 3 of the 7 named the fault in other words.)
- **Checking that the parts the model names are in the query.** By a plain comparison of text, more than 40% of them are not, even where the query is right, and about half where it is wrong. That does not tell
  them apart.
- **Withholding an answer whose check did not finish.** About half of them are right.

## 7. Cost, and what is still to test

Two to three minutes and 3,000 to 4,000 tokens an answer on Qwen4-35B, three to four times the first answer. A reply that runs into the limit takes about nine minutes. So it is off unless asked for.

| Test | What it settles | Rule |
|---|---|---|
| **V1, done** | the list against a plain "is the query right?", after the same first answers, practice questions, two runs | fixed before the run in `new_questions.md`, on the branch `eval/new-questions`: the list stays if it leaves significantly fewer silent errors; the plain look replaces it if it mends at least as many and breaks no more right answers; otherwise undecided, and the list stays |
| **V2, done** | Pipette programs: the saved answers with definitions (`q4t_p1_r1` and `q4t_p1_r2`, 158 practice questions each), run again with today's compiler, repaired where it refuses them, then the review with the rules of §4 and the text that wins V1. After V1 | the review alone mends at least 13 of 316 answers (4%), breaks at most 3 (1%), and more questions get better than worse (sign test per question over both runs, p < 0.05). In SQL the step alone mended 14 and broke 1: 10 questions better, 1 worse. Settings and scorer: `eval/newq/V2.md` and `v2_test.py`, on the branch `eval/v2-review` |
| **C1b, done** | the plain text in SQL on the closed questions, after the saved first answers of C1 (the closed test of §1) | fixed before the run in `new_questions.md`, on the branch `eval/new-questions`: fewer silent errors than without steps (sign test, p < 0.05) and no fewer right answers; against the list at most 2% of the answers more silently wrong and at most 2% fewer right. If it passes, SQL gets the plain text |
| **V3** | an agent that calls Pipette as a tool, with the text of §5 | to be written with that text |

**V1: the plain look won, by the rule fixed beforehand.** 158 practice questions, SQL, two runs, the same first answers:

| | No step | Checks and list | Checks and plain look |
|---|---|---|---|
| Silently wrong, of 316 | 76 | 60 | 55 |
| Right | 240 | 256 | 261 |
| Mended / broken | – | 17 / 1 | 21 / 0 |
| Time and tokens a review | – | 120 s, 3,168 | 70 s, 1,755 |

It is at least as good, not proven better: 9 questions had fewer silent errors with the plain look, 5 with the list (p = 0.42). So on these questions the list was not needed. V1 did not switch SQL,
because the plain text had no closed test yet; C1b below is that test. Which part of
the second look helps was not tested. The text (for Pipette, "program" for "query" and a `pipette` block):

> Your query runs. Before its answer is used, check it again.
>
> It returned {{COUNT}}. {{ROWS}}
>
> Read the question and your query once more. Is the query right?
>
> If it is, end with the single line NO CHANGE. Otherwise end with the corrected query in one \`\`\`sql fenced block. Change only what is wrong; a different way to write the same thing is no reason to change it.

`{{COUNT}}` is "12 rows" or "1 row". `{{ROWS}}` is "The rows:" (or "The first 8:"), an empty line, the column names, then the rows, one a line, with ` | ` between the cells and NULL for an empty one. Without rows it is left
out.

**V2: passed.** The same questions, Pipette programs, with the plain text:

| | Checks | Checks and plain look |
|---|---|---|
| Silently wrong, of 316 | 86 | 60 |
| Right | 226 | 252 |
| Failed | 4 | 4 |

- The review alone mended 28 answers (13 needed) and broke 2 (at most 3). 25 questions got better, 2 worse (p < 0.001). It took about 2 minutes and 2,800 tokens.
- **Both broken answers were lookups.** The model said it wanted to verify the data first, listed invoices or subscriptions, and by the rules of §4 that became the answer. A rule that refuses a new answer with another number
  of columns would have saved these 2 and lost 1 mended answer, too little to build it on.
- **Against SQL with the same step,** Pipette is not ahead on these questions: 60 silent errors to 55 (22 questions with more in Pipette, 15 with more in SQL, p = 0.32), and 252 right answers to 261 (p = 0.12). Neither
  difference is significant, but in content alone Pipette is behind (below). The SQL runs used an older version of the checks and got the definitions as a page, not from the catalog.

**How many of these errors are only labels** (counted on 28 December 2026, after all results were known). On the practice questions, after the second look, about half of SQL's silent errors and a third of Pipette's
have every number and the number of rows as in the reference, and differ only in text, dates or the order of rows: `Goods / Hydration` for "Hydration", `not_paid` for "Not paid". On the closed questions, whose references allow for this, it is at most 2 of 584 in any
version. Practice questions, two runs, silent errors in content + in labels or order:

| | No step | Checks | Checks and list | Checks and plain look |
|---|---|---|---|---|
| SQL | 45 + 31 | 42 + 31 | 27 + 33 | 25 + 30 |
| Pipette | – | 67 + 19 | – | 39 + 21 |

- **The second look mends content, not labels.** The model often prints a stored code or a full path, or numbers the ranges, and sees nothing wrong with it.
- **The split is mechanical, and a reader moves a few answers.** Of the labels in SQL 2 are really wrong without a step and with the list (a wrong month, a contact person for the shop) and none with the plain look; in Pipette 3 are, with
  the plain look. In the other direction, with the plain look 5 of SQL's 30 and 4 of Pipette's 21 are fair answers that the strict comparison of order rejects.
- **In content Pipette is behind SQL:** 39 against 25 with the plain look (16 questions with more in Pipette, 5 with more in SQL, p = 0.03), and 42 against 25 after that reading. The totals above hid that. The comparison was made after the fact, and the SQL runs differ
  in the ways named under V2.

**Why Pipette is behind SQL in content** (read on 28 December 2026). In the 16 questions where it has more such errors, 21 answers are wrong. The language could express every one of them:

| What went wrong | Answers |
|---|---|
| A condition of the question was left out: the location, the start of a running total, services listed with the goods | 10 |
| The calculation or the meaning: the wrong month, the wrong account, prices rounded before they are subtracted | 7 |
| A query that only looks something up became the answer. In 3 of these the second look itself sent it, in 2 of them over a right answer | 4 |

- **Most of the conditions left out are a location** (6 of the 10). The answer about products without stock lists services too, which the question does not rule out in words.
- **Lookups as answers are mostly Pipette's:** 4 with the plain look, against none in SQL with the same text and one in SQL with the list. The 4 have more columns than the question asks for; the one in SQL has as many.
- **In 5 of the 21 the second look came to nothing:** 4 replies did not finish and one corrected query was refused.
- **The four that failed all ask for statistics:** a rolling standard deviation, one over a year, percentiles and a correlation. Two ended at the limit of 16,000 tokens with no program. The other two had a complete one that was refused: the correlation, written by hand,
  for a `take` after a many-to-many join, and the percentiles for a JSON name cast to text, which has nothing to do with statistics.
- **The instructions list only `count`, `sum`, `avg`, `min` and `max`,** though the language has `stddev`; it has no percentile and no correlation. On the 7 practice questions that need one of these, two runs, 9 of Pipette's 14 answers are right after
  the plain look and 13 of SQL's (first answers: 6 and 9). A first answer takes 15,100 tokens on average with all its attempts, against 2,400 in SQL (medians 6,000 and 1,800).

**A check for rounding too early was tried and is not built** (28 December 2026). A query that ranks by a rounded ratio or subtracts rounded prices can name the wrong product or be off by a cent. The check ran such a query again
with eight more decimals and noted a different answer. On the practice questions' stored answers (six arms with two runs each, one of them Sonnet's), it noted none of the 801 right ones that use `round` and 11 that are wrong in content (6 queries, three questions); on LiveSQLBench's development
half none of 255 right queries that use `round` and two wrong ones. But two reviews with queries written for the purpose kept finding right ones that get the note: a list whose rows have different decimals, an average added as a last row, a decimal comma, a rounded value
compared with 0. That is much code and some false notes for few questions. The code is on the branch `feat/early-rounding`. Telling the model to round only at the end costs one line; it was tested with the list of statistics functions and then alone, both below.

**Naming the statistics functions and "round last" in the instructions: missed its rule** (28 December 2026). The language got `median`, `percentile`, `corr`, covariance and regression, and the instructions two changes: the list of
these functions, and one line saying to round only in the last stage. First answers of Qwen4-35B, two runs, against the same questions before:

| Practice questions | Right before | Right with both changes | Needed | SQL |
|---|---|---|---|---|
| 7 that need statistics, of 14 | 6 | 8 | 9 | 9 |
| 20 others drawn at random, of 40 | 30 | 25 | 27 | 27 |
| 4 on rounding, of 8 | 2 | 6 | no rule, too few | 4 |

- **So neither change went into the instructions** on this test. The functions stay in the language: they change nothing for a program that does not use them (382 saved programs give the same results).
- **The model does use the functions:** 7 of the 14 statistics programs do. Three still failed, on a pair of months joined to itself and on a daily balance per account, not for want of a function.
- **The losses among the others are not about statistics or rounding:** of 6 answers that were right before, two left out "top 5", two gave the right rows in the wrong order, and two have other values. One went the other way. That can be chance (p = 0.13),
  and one test of both changes cannot say which of them, if either, did it.
- **Two of the 6 took the top 15 `by` a value and gave no `sort` after it,** so the rows came out in no order. The language now returns such rows in the order they were taken.

**"Round only in the last stage", alone: passed, and now in the instructions** (28 December 2026). Qwen4-35B, first answers, the instructions with and without this one line, both run anew. The rule was set before the runs:

| Practice questions | Right without | Right with | Needed |
|---|---|---|---|
| The 4 on rounding, six runs, of 24 | 8 | 16 | 14 |
| 40 not used in the test above, one run, of 40 | 21 | 24 | 18 |

- **The gain is in three questions,** right 8 times of 18 without the line and 16 with it. Without it, programs subtracted rounded prices, divided rounded rates or ranked by a rounded ratio.
- **In the fourth the line removes a wrong order, but the answers stay wrong for other reasons.** All six programs without it ranked by a rounded percentage, and in five of them two shops changed places; with it none did.
- **It shows what the line does where early rounding matters, not how often that is.** These questions were picked because it was known to break three of them, of the 158 practice questions; these runs add the fourth.
- **The 3 more among the 40 are not a gain:** 8 answers became right and 5 stopped being right. Two answers failed with the line and none without it, neither over rounding. One run shows no harm large enough to see; it cannot rule out a small one.
  Half of the 40 were drawn from questions where an earlier answer had rounded early.
- "Right" allows a number that was not rounded as asked. Taken strictly it is 7 and 16 of 24, and 15 and 17 of 40. The runs used the compiler from before `take` kept its order.
- **Exceptions the line does not name:** a floating-point `percentile` is compared with a threshold after rounding (see the README), a question can ask for rounded groups or ranks, and money booked per line is already rounded, so its total is the sum of the booked amounts.
  No answer in these runs was seen to go wrong over the first two. The line is kept as tested.

**All 158 practice questions again, with everything added since V2: 38 real errors after 43, and SQL is still ahead with 27** (29 December 2026). Qwen4-35B, Pipette programs, two runs, the plain second look and the question about another number of columns. V2 is the last full count, above; "with the list" is the second look that asks for a list of requirements.
How to read the result was fixed before the runs: wrong in content plus failed, at most 30 of 316 for a closed gap, 31 to 38 for better, 39 or more for no gain. It is 38, the last number of the middle band.

| Of 316 answers | Right | Wrong in content | Only labels or order | Failed | Content + failed |
|---|---|---|---|---|---|
| Pipette now, first answers | 219 | 67 | 23 | 7 | 74 |
| Pipette now, after the second look | 257 | 37 | 21 | 1 | **38** |
| Pipette in V2, stored | 252 | 39 | 21 | 4 | 43 |
| SQL with the list, stored | 256 | 27 | 33 | 0 | 27 |

- **The step from 43 to 38 may be chance:** 13 questions are better and 10 worse (p = 0.68). Most of it is failed answers, 4 to 1; wrong in content went from 39 to 37. Against SQL 17 are worse and 7 better (p = 0.06),
  and against SQL with the plain look, which has 25 such errors, 16 and 6 (p = 0.05).
- **The split decides the band by a hair.** One question counted here is off by a cent (2 answers); one counted as a label names a contact person instead of the shop (2 answers). Moving only the second would give 40.
- **The set flatters Pipette.** Several of the changes were made after reading errors on these questions. The SQL answers are from before the newest SQL checks.
- **Half of the 38 leave out one condition.** That condition alone was added to these 19 programs, and all 19 answers became right in content:

| Condition left out | Pipette now | Pipette in V2 | SQL with the list |
|---|---|---|---|
| The location, the distribution center (6 questions) | 10 of 12 | 6 | 5 |
| Goods only, without services (4 questions) | 7 of 8 | 7 | 6 |
| Deliveries, without returns (1 question) | 2 of 2 | 2 | 0 |

  The columns for V2 and SQL count real errors on the same questions, whatever their cause. The questions were picked by Pipette's errors in this run, so its column is the highest by construction.
- **The second look rarely finds it.** On the 12 answers to the six location questions it added the location in 2, which became right, and missed it in 10. Of those 10 replies 8 are only NO CHANGE, some with the program repeated; the 2 with an explanation do not mention it.
- **Services among the goods are partly a reading, not an oversight:** one reply says that the question uses "goods" for products in general, another sees the services and keeps them.
- **What fits is a rule that is designed and not built:** `must_state` in `column_facts.md` §2.3. A person marks the columns that tell such rows apart, here the warehouse and the kind of product. A program that neither restricts nor
  shows one is refused, or gets the default if the person declared one. The mark has to be on the warehouse or the location itself: 4 of the 10 programs already filter on the kind of location (`internal`), which both places share.
- **A refusal would disturb more than it helps here.** By a rough text search, it would stop 38 answers that are right, or wrong only in labels, to catch 18 with wrong content. A note in the second look is the milder form: tested next.
- **Six more add up the wrong accounts:** three take a bank balance by its journal, two of them without looking at the account and one with other current assets in it; three pick accounts by type or code and not by name. No single cause covers more than a few of the other 13.

**A note that says what the answer covers: passed, 19 real errors down to 2, none added** (29 December 2026). When a program neither restricts nor shows a choice that a person has marked, the second look says so, between the rows
and the question whether the program is right:

```
The program does not say which of these it is about, so its answer covers all of them:

- place: both the distribution center (SPK) and the showroom (SHOW)

If the question is about only some of them, the program needs that condition. If it is about all of them, nothing is missing here.
```

Two choices were marked, the place and the kind of product (goods or services). The note never sees the question. 77 of the 316 answers above get it; the other 239 are asked exactly what they were asked before, so they were not run
again. The saved conversations were continued with the note as the only difference. The rule was fixed before: at most 11 real errors among the 77, and at most 2 good answers spoiled.

| The 77 answers | Right | Only labels or order | Real errors |
|---|---|---|---|
| Before the second look | 49 | 4 | 24 |
| After it, without the note | 54 | 4 | 19 |
| After it, with the note | 68 | 7 | **2** |

- **Both marks work:** place 12 to 0 of 40 answers, kind of product 7 to 2 of 37. 10 questions are better and none is worse (p = 0.002).
- **It did not lead to conditions nobody asked for.** Every place or kind condition the model added is one its question names.
- **"Goods" is still missed at times.** The reference needs that condition in 20 of the noted answers; the model added it in 13. Five of the other 7 are right only because no service reached the answer. Where the question asks for one place, it was added in 16 of 16. So the note
  on the kind of product is less reliable than "7 to 2" looks.
- The 2 that are left are one question in both runs: the model was shown the note and answered NO CHANGE.
- **All 316 answers would then have 21 real errors:** 271 right, 24 wrong only in labels or order. That is below the line of 30 for a closed gap.
- It took no longer: 116 s per second look in this run, against 148 s for the same answers without it.

**What this does not show.** The marks were picked after reading the errors on these same questions, so the gain is flattered; only the lack of harm is measured fairly, and only for these 77 notes. The 77 were not asked again without the note, so the 19 is one draw; 17 mended and none broken is hard to explain by chance. And **21 is not a lead over SQL's 27:** SQL's answers were made without a note,
and 11 of its 27 errors are on the same questions as the 19. SQL needs the same test before the languages are compared again.

**The same test in SQL: passed** (29 December 2026). The same marks, on the saved SQL answers of the practice run. 59 of the 316 leave a marked choice unsaid; the second look (the list) was asked again with the note.

| The 59 answers | Right | Wrong only in labels or order | Real errors |
|---|---|---|---|
| Second look, saved | 37 | 9 | 13 |
| With the note | 45 | 11 | **3** (at most 7) |

- **1 good answer was spoiled** (at most 2): in inventory-17 the model moved the period from the day of shipping to the day of the order, which the note does not ask for.
- Counted by note (some answers get two, so 65 in all): it led to a condition in 24 of the 48 cases where the reference has one, against 1 without it, and in none of the 17 where the reference covers everything.
- **All 316 answers would then have 17 real errors in SQL** (264 right), against 21 for Pipette (271 right). So with the note in both, the languages are about level, and the note helps both by about as much.
- The gain is flattered here too: the marks come from errors on these questions. On new questions it was much smaller (next).

**On questions nobody had read: no clear gain** (30 December 2026). Blind sessions of another model wrote 80 questions about the practice company; 77 were kept, those where a checker and two more sessions got the same rows. For 72 of them the checker named a likely mistake that changes the answer. The rule was fixed before the model answered any of them and before anyone on
the project had read one; the marks before they were written, but for columns that pick out one product or site, which a code review added to them afterwards. The rule: real errors among the noted answers of both languages had to fall by a third. One run, Qwen4-35B:

| Real errors | First answers | Second look | With the note |
|---|---|---|---|
| SQL, 77 answers | 29 | 19 | 16 |
| Pipette, 77 answers | 29 | 22 | 21 |
| Both, only the 64 answers that got a note | | 21 | 17 (6 mended, 2 not mended that were without it, p = 0.29) |

- **The second look holds:** 17 answers mended and none spoiled (p < 0.001), on questions harder than the practice ones.
- **The note works on what it is about, and that was rare here.** Of the 21 errors, 6 left out a site or a kind of product. The note got the condition added in 5; 3 of those became right, and 2 were wrong for another reason too. The other 3 mended answers changed something the note does not name. On the practice
  questions nearly every error was of this kind, because the marks had been picked from them. One more goods error got no note, because the program never read the product table.
- **It does no measurable harm:** 2 answers that the look without the note had mended stayed as wrong as they were at first (2 of 43, as many as the rule allowed). No answer that was right at first was lost. It stays: it costs nothing without `choices`, and a person marks a choice after seeing it go wrong.
- **Pipette is not ahead of SQL:** with the note it has fewer real errors on 4 questions and more on 9 (p = 0.27).
- **What the 37 errors left are** (read once, not blind, and checked by a reviewer): a fact about the database that the model did not know or use, 12; a condition of the question left out, 9; showroom sales counted twice, as till sales and as stock moves, 6; the sign of an amount, 4; order, form or rows of zeros, 4; other, 2.
  Many of these facts were on the page the model had, but in passing: a column description says that `qty_delivered` is less returns, a table description that transfers include showroom sales. Whether stating them as rules in the definitions (`catalog_definitions.md`) helps is untested.
- **Tried on saved answers and not built:** a warning for a column that is never positive (35% of flagged practice answers are wrong, against 25% of all), and one for a `scalar` that does not name the outer row beside others that do (34 right answers flagged for 5 wrong).
- One Pipette answer was lost because our catalog file lacked a column that the page of definitions names (`create_date`).

**C1b: passed, by one answer.** The 292 closed questions, SQL, two runs, the same first answers as C1:

| | No step | Checks and list | Checks and plain look |
|---|---|---|---|
| Silently wrong, of 584 | 131 | 87 | 97 (at most 98) |
| Right | 451 | 494 | 485 (at least 483) |
| Mended / broken | – | 45 / 2 | 36 / 2 |
| Time and tokens a reply | – | 155 s, 4,036 | 135 s, 3,204 |

- Against no step, 34 questions have fewer silent errors and 2 have more (p < 0.0001). So a second look works on closed questions in either wording.
- **The checks were run again, with the model's repairs.** They left 124 silent errors this time and 127 in the list's run, so the plain look started 3 ahead, more than the one answer it passed by. After the checks it left 27 fewer, the
  list 40 fewer.
- Against the list, 6 questions have fewer silent errors and 16 have more (p = 0.053). In V1 it was the other way round. Over both sets it is 152 against 147 of 900.
- 2 questions are wrong with the plain look and right in every version of C1. Their references were not rechecked; that could move the count by a few answers.

**What follows**

- **SQL keeps the list,** against the rule, which said to switch if the plain text passed. The user decided this on 27 December 2026, after seeing the result: the limit was met by one answer, the list left fewer silent errors on the closed questions, and the plain text
  saves only 20 seconds a reply there.
- For Pipette programs only the plain text has been tested, and only on practice questions. `--review` sends it since 27 December 2026.
- **Short questions and dialogs** come with `dialog.md`. The prompt goes through "the question", so conditions carried over from an earlier step need other words. That pilot is too small to settle it.

**The note in the tool** (agreed on 29 December 2026; built for Pipette programs, and for SQL after it passed there)

A list in the catalog, written by a person:

```json
"choices": [
  {"name": "place", "covers": "both the distribution center (SPK) and the showroom (SHOW)",
   "reads": ["stock_picking", "stock_move", "stock_move_line", "stock_quant", "stock_scrap"],
   "stated_by": ["stock_warehouse.*", "stock_location.id", "stock_location.complete_name", "stock_picking.picking_type_id",
                 "stock_move_line.location_id", "stock_move_line.location_dest_id"]},
  {"name": "kind of product", "covers": "both goods and services",
   "reads": ["sale_order_line", "purchase_order_line", "pos_order_line", "account_move_line"], "and_reads": ["product_product"],
   "stated_by": ["product_template.type"], "narrowed_by": ["product_template.name", "product_category.name", "product_category.complete_name"]}]
```

(Shortened: `stock_move` and `stock_quant` have location columns of their own, and a product can also be picked out by its code or its id.)

- **When the note appears:** the program reads one of `reads`, and one of `and_reads` if there is such a list, and states the choice nowhere. `run --review` then puts the text above into `review.text`. Nothing is refused and no answer changes by itself.
- **`stated_by`:** using such a column anywhere in the program states the choice, as a condition or as something shown. **Only what the program writes counts,** not the keys of the join behind a path: `location.usage` joins on `stock_location.id`, and
  counting that would silence 20 of the 40 notes on the place, 4 of them on errors the note mended. For the same reason an equality between two columns in a join the program writes itself states nothing.
- **`narrowed_by`:** such a column counts only when it is compared with a value. It must be the column itself, also renamed or as a part or spelling of its text (`lower(...)`, `->>`, `split_part(...)`), and not a rank or a total computed from it: `rk <= 3` after a rank over the product's name narrows nothing (sales-03 and sales-08, run 2). A program about one product by its name covers only that product, and the note would be false; the test sent 4 such notes, without harm. A program that merely *shows* the product's
  name narrows nothing. If showing the name counted, 28 of the 37 notes on the kind of product would be gone, and 36 with the category columns too.
- **Why two lists of tables:** `product_product` alone would add 33 notes, nearly all on stock programs, some false and none tested. The four line tables alone would mark accounting programs that have no product in them.
- **Why not `must_state`** (`column_facts.md` §2.3)? That rule refuses or applies a default, and it asks for one column. Here several columns can name the place, and a refusal would stop many right answers. The two can live side by side:
  `must_state` for rows nearly every question leaves out, such as drafts, and `choices` where both readings are common.
- **What the program returns counts as shown,** also when it is not written: `stock_picking | filter state = 'done'` returns `picking_type_id`.
- **More that states nothing:** the two sides of any comparison of two columns, and of `x in (... | keep y)`, which are joins too; a column that is only kept or renamed, until it is returned, grouped or compared; and a null test.
- **More that narrows:** `between`, a column that is a condition by itself, dotted json names, and parts or spellings of the name (`split_part`, `initcap`, `max(name)` of one product's rows). A column of constants (`values`, `series`, `derive c = 'a'`) is a value, not a key. **`!=`, `not in`, `not like` and `not (name = ...)` narrow nothing:** without gift
  cards the answer still covers both kinds. A program that leaves out one category by name, and with it all services, gets a note that is not quite true; the test's 4 false notes did no harm.
- **Known gaps.** A false note: the name returned by a `case` or a `scalar`, joined with other text (`||`), or taken with `max` over a path, and compared later; a comparison with something computed from a column of constants (`= upper(w)`). A hidden note: a condition that only splits the answer (`sum(amount where category.name = 'Tents')` beside a total), `product_id > 0`, and exclusions in other words (`lacks(...)`, `strpos(...) = 0`, `not (... ?? false)`).
- **A table or column the catalog does not have is an error,** because a misspelt one would make the note wrong without a word.
- **Checked on all 316 programs of the practice run** (315 that worked). The build gives the notes of the test but for six, all expected: the 4 false notes are gone (time-18 and time-21, both runs), and both runs of inventory-17,
  which have a note on the place, get one on the kind of product too.
- **SQL has the same rules** (`src/sqlsaid.rs`), on the columns a query uses, followed through CTEs and subqueries. A bare column that a CTE or a subquery passes on says nothing until it is used; `distinct on` uses it, and so does an `order by` that is seen or that a `limit` follows. The checks do not depend
  on any of this. On all 315 different queries of the practice run it gives the notes of the test. On 2,880 queries of earlier runs it differs in four that the test's parser could read: twice for a `!=` or `not like`, which narrow nothing here, and twice where a review found
  the test's note false (a name read with `jsonb_each_text`, and `'Tents' = any(string_to_array(...))`). Both versions follow the same rules, so this does not show that the rules are right.
- **Known gaps in SQL,** besides those above. A false note: a name joined with other text or taken from a `case` before it is compared, `name @> '{...}'`, a whole row returned as json, a list of columns searched for a value (`'A1' in (code, old_code)`), `order by 1` with a `limit` inside a CTE. A hidden note: a location held to a subquery that names no place
  (`= (select id ... where usage = 'customer')`, or `= any(ids)` with ids gathered by `array_agg`), and exclusions with a subquery (`not in (select ...)`, `not exists (...)` on a name). A query the parser cannot read, such as one with `lateral ... with ordinality`, gets no note, as it gets no checks.

| Decision, all agreed as picked | Pick |
|---|---|
| 1. Build it for Pipette programs now, and for SQL only after the same test on SQL's saved answers? | yes |
| 2. A list of its own, `choices`, and not a mild form of `must_state`? | yes |
| 3. Show the note only in the second look, and not to the person? The person would see it on many right answers. | yes |

## 8. Decisions

All five agreed as picked, 26 December 2026.

1. **An option on `run` that adds the text, with the conversation left to the host?** The others: only publish the text in the README, which is less work but every host fills in the rows its own way; or a command
   that calls a model, which ties Pipette to a provider and its keys. *Pick: the option.*
2. **Off by default?** *Pick: yes,* for the time it costs. Nothing for agents before V3.
3. **Tell the person when the rows changed or the check failed, and otherwise say nothing?** *Pick: yes.*
4. **Build it now, and recommend it only for SQL until V2?** *Pick: yes.*
5. **Run V2 on Qwen4 after V1?** *Pick: yes.* About 12 hours on the test machine: the step took two minutes in SQL, and a reply in Pipette takes about twice as long.
