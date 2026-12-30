# The note about what the answer covers, for SQL

Written on 29 December 2026, before any SQL answer was made with the note.

**Why.** For Pipette programs the note cut 19 real errors to 2 on the practice questions (`newq/NOTE.md` on `eval/v2-review`, docs/design/coverage_step.md). SQL
has not had it, so the two languages can't be compared, and `run --review` should not add it to SQL untested.

**The note.** As for Pipette, with "query" for "program", between the answer's rows and the list of what to go through (prompts/coverage.md, which stays SQL's
text). `newq/choices_sql.py` finds the queries by the columns they use, with the rules proposed for the tool: join keys state nothing, a product's name counts
only when it is compared with a value. The marks are `newq/marks_choices_odoo.json`: place, and kind of product.

**Which answers.** The practice run in SQL with the checks and the requirement list (V1): 158 questions, two runs. 59 of the 316 answers get a note (32 questions;
place 32 answers, kind of product 33). The other 257 are asked what they were asked before, so their saved results stand. The 59 conversations are rebuilt from the
saved replies; a dry run did so for all 59 with the same queries.

| The 59 | right | labels or order only | real errors |
|---|---|---|---|
| before the look | 35 | 9 | 15 |
| after it, without the note | 37 | 9 | 13 |

**Settings.** As in V1: Qwen4-35B, thinking on, temperature 0, 16,000 tokens, the same checks.

**The rule.** A real error is an answer that is wrong in content or that failed.

- **Passes:** at most 7 real errors among the 59, and at most 2 of the 46 answers that were right or wrong only in labels become real errors. `run --review` may then add the note to SQL too.
- **Helps, not enough:** 8 to 10 real errors, with the same limit on harm. Read the replies before deciding anything.
- **Fails:** 11 or more, or more than 2 spoiled.

The line for a pass is the same share as for Pipette (at most 11 of 19).

Also reported, without a rule: each mark apart, conditions added where the question asks for none, the time, and all 316 answers beside Pipette's with the note (21 real errors).

**What a pass would not show.** The marks were picked after reading Pipette's errors on these same questions, and 11 of SQL's 27 errors are on them, so the gain is
flattered in SQL too. How much the note helps elsewhere needs other questions.

## Result (29 December 2026): passed

| The 59 answers with a note | Right | Wrong only in labels or order | Real errors |
|---|---|---|---|
| Second look, saved | 37 | 9 | 13 |
| Second look with the note | 45 | 11 | **3** |

- **1 of the 46 good answers was spoiled** (2 allowed): inventory-17, run 2, where the model moved the period from the day of shipping to the day of the order. The note did not ask for that. 8 questions got better, 1 worse.
- **By mark:** place 32 answers, 5 real errors to 1; kind of product 33 answers, 8 to 3 (some have both).
- **Conditions added:** where the reference states the marked choice, the note led to a condition in 24 of 48 cases, against 1 of 48 without it; in the other 24 it is often redundant. Where the reference covers everything, none was added (0 of 17).
- **The 3 left:** sales-14 (run 1, NO CHANGE), sales-36 (run 2, the reply was cut off while thinking) and the spoiled one.
- **All 316 answers would have 17 real errors** (264 right, 35 label), against 27 without the note and 21 for Pipette with its note.
- **Time:** 106 s a reply, against 166 s for the same answers in the saved run.

The marks were chosen after reading errors on these questions, so the gain is flattered here as it was for Pipette. FRESH.md tests both on questions nobody had read.
