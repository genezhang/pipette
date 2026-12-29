# All 158 practice questions with today's Pipette: settings and how to read it

Written on 28 December 2026, before the run.

- **Pipette:** main at `a631c2a`, compiler and instructions. New since the last full count (24 to 27 December): statistics functions in the language, the order of a top N, values in unmatched rows of an outer join,
  the balance and missing-total checks, the zero-column note, the line on rounding last, and the question about another number of columns after the second look.
- **Same as before:** 158 questions, two runs, Qwen4-35B with thinking on, definitions in the catalog, at most 3 attempts for the first answer; then the checks with at most 3 repairs and one second look with the plain question
  (`newq/review_run.py` on branch `eval/v2-review`, now with `--ask-columns`).
- **Compared with stored answers,** not run anew: Pipette's last full count (V2) and SQL with the requirement list (V1), which is what `--review` sends for SQL. SQL's texts have not changed since; its newer checks are not in the stored answers.

| Stored, of 316 | Right | Wrong in content | Labels or order only | Failed | Content + failed |
|---|---|---|---|---|---|
| Pipette, V2 | 252 | 39 | 21 | 4 | 43 |
| SQL, list | 256 | 27 | 33 | 0 | 27 |

**Main figure:** wrong in content plus failed, after the second look.

- **At most 30** (one point of a hundred above SQL) **and at least 253 right:** the gap on these questions is closed. I would propose Pipette against SQL on the closed questions.
- **31 to 38:** better, not closed. The remaining errors are read first; the closed questions stay closed.
- **39 or more:** the changes did not carry over to the full set.

Reported besides: each question's change against V2 and against SQL (sign tests), labels apart, and first answers before the second look.

**Limit:** several of the changes were made after reading errors on these same questions, so this set flatters Pipette. A closed gap here is a reason to run the closed test, not a result of its own.

## Result (29 December 2026)

Both runs complete, 158 questions each, inputs unchanged, 28 December 19:30 to 29 December 06:21.

| Of 316 | Right | Wrong in content | Labels or order only | Failed | Content + failed |
|---|---|---|---|---|---|
| First answers | 219 | 67 | 23 | 7 | 74 |
| After the checks | 230 | 62 | 23 | 1 | 63 |
| **After the second look** | **257** | **37** | **21** | **1** | **38** |
| *Stored:* Pipette, V2 | 252 | 39 | 21 | 4 | 43 |
| *Stored:* SQL, list | 256 | 27 | 33 | 0 | 27 |

**By the rule: better, not closed** (31 to 38), at the last number of that band. The closed questions stay closed.

- **Against V2** 13 questions are better and 10 worse (sign test p = 0.68), so the step from 43 to 38 may be chance.
- **Against SQL** 17 are worse and 7 better (p = 0.06).
- The second look mended 25 answers in content and broke none. The question about the number of columns was asked once.

**What the 38 are.** For the first three rows the missing condition alone was added to the program, and all 19 answers were then right in content (14 right, 5 with other labels or number format).

| Cause | Answers | Questions |
|---|---|---|
| The location is left out ("in the distribution center") | 10 | inventory-10, -12, -18, -19, -23, -26 |
| Services are listed with the goods | 7 | sales-06, -11, -14, inventory-02 |
| Returns are counted with the deliveries | 2 | inventory-14 |
| The wrong accounts are added up: by journal (3), or by type or code instead of name (3) | 6 | accounting-03, -08, -09 (run 1), -19, -23 |
| Other, one or two answers each | 13 | accounting-09 (run 2), -14, -30, sales-05, -34, inventory-13, -20, subscriptions-16, -23, time-19 |

- **The location is where Pipette differs from SQL.** On the 12 questions that name one, Pipette's final answers leave it out in 14 of 24, SQL's in 6. The goods are missed in SQL too, on 3 of the 4 questions.
- **The second look rarely sees it:** it added the location in 2 of the 12 answers to these six questions and missed it in 10.
- **The band is decided by a hair:** sales-34 (2 answers) counts as content and is off by a cent, sales-27 (2) counts as a label and names a contact person. Moving only the second gives 40.

*Limits:* the causes were read by one reader who knows the reference queries, then checked by a second, who corrected the bank accounts and the second look. Adding a condition shows that it is enough, not why the model left it out.
