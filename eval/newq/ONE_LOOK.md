# One look where two answers agree, two where they differ: rule, written before the run

**Status:** 31 December 2026: **works** (4.8% without a warning, 12.1% today; at most 9.0% was allowed). Rule fixed in `254d8aa`, run from 09:11 to 19:22.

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

## Result

146 questions, two runs, no faults, locked files unchanged. Counts only.

```
all: 146 questions, 292 answers; looks needed for 76
  one answer and its look  content 35, failed 3, label 4, right 250
  two answers              content 12, content warned 23, failed 3, label 3, label warned 1, right 236, right warned 14
  in content        today 12.1%, without a warning 4.8%, right answers warned about 5.9%
  RULE: works
  any silent error  today 13.5%, without a warning 6.0%, right answers warned about 5.6%
```

| The same answers, other steps | Wrong in content without a warning | Ratio to today, 95% by drawing the questions again | Right answers warned about |
|---|---|---|---|
| **One look where they agree, two where they differ** (the test) | 4.8% | 0.39 (0.16 to 0.61) | 5.9% |
| Look only where they differ (`SAMPLED.md`) | 5.6% | 0.46 (0.19 to 0.73) | 6.0% |
| A look at both, always | 4.0% | 0.33 (0.09 to 0.55) | 6.7% |

- In 21 questions the two answers still differ after their looks: one is right in content in 17, neither in 4.
- Time with both attempts side by side: median wait 210 s (today 175 s), 193 s where they agree, 325 s where they differ. Model time a question 406 s (today 250 s).
- The same 146 questions at temperature 0 (C1, after the look): 47 wrong in content, 35 now. On the practice questions there was no such difference, so this is not read as a gain.
- The other 146 closed questions have no answers at these settings and stay for a later test.

An independent recount, by someone who read the rule but not the script, confirmed the counts, the word, the choice of the 146 and the settings.
