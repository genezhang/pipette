# Two answers at the model's own settings: rule, written before the run

**Status:** 30 December 2026: rule fixed (`d04d2ab`), then the run started at 16:42.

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
