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
