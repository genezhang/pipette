# Two answers at the model's own settings: rule, written before the run

**Status:** 31 December 2026: **undecided** (12.2% without a warning, 13.6% today; at most 10.2% was needed). Rule fixed in `d04d2ab` on 30 December, run from 16:42 to 03:30.

**Why.** Every run so far used temperature 0. That is common in benchmarks, since it makes runs nearly repeatable, but it is not how the model is meant to be used: Qwen4-35B's own `generation_config.json` says temperature 1.0, top_p 0.95, top_k 20.
And two attempts at temperature 0 differ only through the server's numerical noise (`TWICE.md`). Two questions:

1. With the recommended settings for both attempts, does a warning when they differ still help?
2. Are single answers better or worse than at temperature 0?

**Run.** SQL, Qwen4-35B, thinking on, temperature 1.0, top_p 0.95, top_k 20, min_p 0, no fixed seed. The 158 practice questions and the 77 of `FRESH.md`, two runs. First answers, then checks and the second look with the requirement list for every answer.
All else as in the saved runs: 470 answers.

**Steps counted** (`docs/design/two_answers.md` §3; `sampled_test.py`). The two first answers of a question, after the checks, are compared as in `TWICE.md`. The same: the answer is shown as it is. They differ or one failed: both after their second look; a warning if they still differ.
A failed other attempt gives no warning. Each run's answer counts once as the one shown.

**Rule for question 1.** *Today* is one answer with its second look, from the same run. Wrong means wrong in content: a wrong label or order alone counts as right.

| Word | Share silently wrong among answers without a warning | Right answers with a warning |
|---|---|---|
| works | at most 0.75 of today's | at most 15% |
| undecided | more than 0.75 of today's, but less than today's | at most 15% |
| does not work | today's or more | or more than 15% |

*Undecided* means no recommendation before a test on other questions.

**Question 2 has no rule.** Reported: right, silently wrong and failed answers, first and after the look, beside the saved runs at temperature 0.
Also reported: all silent errors; each set alone; how many questions needed looks; the time.

**Known when this was written.** The saved practice runs at temperature 0, with the same script:

```
all: 158 questions, 316 answers; looks needed for 60
  in content        today 8.5%, without a warning 5.7%, right answers warned about 8.3%
  any silent error  today 19.0%, without a warning 14.6%, right answers warned about 6.3%
```

That is 0.67 of today's, on 16 wrong answers without a warning. The practice questions and the 77 have been read and used before, but not to choose anything about this warning.

## Result

235 questions, two runs, no errors, locked files unchanged.

```
all: 235 questions, 470 answers; looks needed for 128
  one answer and its look  content 64, label 25, right 381
  two answers              content 47, content warned 34, label 9, label warned 15, right 330, right warned 35
  in content        today 13.6%, without a warning 12.2%, right answers warned about 12.9%
  RULE: undecided
  any silent error  today 18.9%, without a warning 14.5%, right answers warned about 9.6%
```

By question set, in content: practice 10.8% to 7.5% (0.70); the 77 newer ones 19.5% to 21.2%, worse than today.

**Why (counted afterwards).** Of the 47 wrong answers without a warning, 42 are from questions where both first answers agreed, so that no look was taken. In 18 of the 42 (11 questions) the answer's own second look gives a right one; over all agreeing pairs it spoils 1.
So two attempts can share a misreading, and here the second look found many of these. In the saved runs at temperature 0 it mended fewer: 2 of 12 on the practice questions, 6 of 36 on the closed ones.

**Other ways to combine the same answers (afterwards, so findings, not tests).** Wrong in content; the ratio is to today's.

| | This run, 235 questions | Closed 292, saved runs at temperature 0, counts only |
|---|---|---|
| Today: one answer, one look | 13.6% | 15.0% |
| Look only where the two differ (the tested steps) | 12.2% (0.89) | 8.4% (0.56) |
| **One look where they agree, two where they differ** | **7.8% (0.57)** | **7.4% (0.50)** |
| A look at both, always | 6.6% (0.49) | 6.9% (0.46) |

Chance, by drawing the questions again at random (95%): the tested steps 0.89 (0.64 to 1.17), one look where they agree 0.57 (0.39 to 0.73). The columns differ in both questions and temperature. On the same practice questions the tested steps gave 0.67 at temperature 0 and 0.70 here,
so the 77 newer questions pull this result down.
One look where they agree always shows the same answer as today; all it adds is the warning.

Right answers with a warning: 12.9%, 12.3% and 13.5% here, 6.5%, 6.5% and 7.1% there. For "one look where they agree", the 77 newer questions give 13.6% against 19.5% (0.70) and the practice ones 4.7% against 10.8% (0.44).

Time with the two attempts side by side, median wait and mean model time a question: today 128 s and 165 s; the tested steps 53 s and 188 s; one look where they agree 134 s and 257 s; a look at both 146 s and 330 s.

Of the 47 questions whose two looked-at answers differ, one is right in content in 29, both in 13 (they differ in labels or columns that do not count against them), neither in 5.

**Question 2, single answers.** No clear difference from temperature 0. Right in content before the look: practice 82.9% (temperature 0: 86.7%), the newer ones 67.5% (66.2%). Right in content after the look: practice 89.2% (temperature 0: 91.5%), the newer ones 80.5% (75.3%, one run). By question, 24 got worse and 19 better (sign test p = 0.54).
Two first answers differ in 44 of the 158 practice questions (temperature 0: 30); in all 235, in 64.

An independent recount from the raw records confirmed the counts, the verdict and the settings used.
