# One look where two answers agree, two where they differ: rule, written before the run

**Status:** 31 December 2026: rule fixed, run started after this commit.

**Why.** `SAMPLED.md` came out undecided, and the order below was found in its answers afterwards (0.57 of today's, 95% range 0.39 to 0.73). So it needs a test on other questions.

**Questions.** 146 of the 292 closed ones: the first 146 when sorted by the SHA-256 of `W1b:` and the question's id. Chosen without looking at the questions or at how they were answered before. They stay unread; only counts are printed. The other 146 are kept for a later test.

**Run.** As in `SAMPLED.md`: SQL, Qwen4-35B, thinking on, temperature 1.0, top_p 0.95, top_k 20, min_p 0, no fixed seed, two runs, first answers, then checks and the second look with the requirement list for every answer. 292 answers.

**Steps counted** (`one_look_test.py`). The two first answers of a question, after the checks, are compared as in `TWICE.md`.

- They agree: the answer shown gets its second look. No warning, whatever the look changes.
- They differ, or one failed: both get their second look, and a warning if they still differ. A failed other attempt gives no warning.

Each run's answer counts once as the one shown. The answer shown is always today's answer (one attempt and its second look), so all the second attempt can add is a warning.

**Rule**, the same as in `SAMPLED.md`. Wrong means wrong in content: a wrong label or order alone counts as right.

| Word | Share silently wrong among answers without a warning | Right answers with a warning |
|---|---|---|
| works | at most 0.75 of today's, from the same run | at most 15% |
| undecided | more than 0.75 of today's, but less than today's | at most 15% |
| does not work | today's or more | or more than 15% |

*Works* means the README recommends it for SQL. Otherwise it recommends nothing, and `pipette compare` stays as a tool.

Also reported: all silent errors, the tested steps of `SAMPLED.md` and a look at both on the same answers, chance ranges, how many questions needed both looks, and the time.

**Known when this was written.** On the answers of `SAMPLED.md`, where the order was found: 13.6% to 7.8%, right answers warned about 12.3%. On all 292 closed questions, from the saved runs at temperature 0, counts only: 15.0% to 7.4% (0.50), right answers warned about 6.5%.
The 146 are part of these 292, so the questions are not new to the order; the answers are.
