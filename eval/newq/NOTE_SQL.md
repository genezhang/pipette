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
