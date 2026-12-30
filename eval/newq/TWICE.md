# A warning when two answers differ: rule, written before the count

**Status:** 30 December 2026: **passes** (result below). The rule was committed before the count (`6493cca`). Uses saved answers only.

**Question.** `docs/design/ask_twice.md` was tested on 24 December and narrowly missed its mark (ratio 0.65 to 0.70, 0.60 needed). Since then the first answers have become better: definitions, checks and the second look
with the requirement list. Do two answers that differ now point to a silent error often enough to warn the user?

**Data.** The 292 closed questions, SQL, C1's two runs after both steps (`c1_steps_r1`, `c1_steps_r2`, `both.jsonl`). Each answer counts once as the answer, with the other one as its check. No new runs. Only counts are printed; nobody reads the questions.

**The warning.** The two results do not have the same rows, compared as in `score.py` from either side, in any order. The comparison knows nothing about the reference. If one attempt failed, the other is shown without a warning, as in `ask_twice.md` §2.

**Marks, the same as in December,** taken twice:

| | Wrong means | Needed |
|---|---|---|
| 1 | any silent error, as in C1 and in December | share of wrong answers among those without a warning at most 0.60 of the share among all; at most 15% of the right answers warned about |
| 2 | wrong in content; a wrong label or order alone counts as right | the same |

| Word | When |
|---|---|
| passes | both |
| passes for content only | mark 2 but not mark 1 |
| fails | mark 2 not met |

**What was known when this was written.** C1's totals (87 silent, 494 right, 3 failed over both runs), but not how the two runs relate. On the practice questions (158, SQL, the same steps) the script gives the figures below. They do not count for the rule.

```
any silent error: 158 questions, two answers each: right 256, wrong 60, failed 0
  warned 38: right 17, wrong 21; not warned: right 239, wrong 39
  wrong: 19.0% of all shown, 14.0% without a warning, ratio 0.74 (95% interval 0.57 to 0.86); right answers warned about 6.6%: not met
wrong in content: 158 questions, two answers each: right 289, wrong 27, failed 0
  warned 38: right 25, wrong 13; not warned: right 264, wrong 14
  wrong: 8.5% of all shown, 5.0% without a warning, ratio 0.59 (95% interval 0.29 to 0.83); right answers warned about 8.7%: met
RULE: passes for content only
```

## Result, 30 December 2026: passes

```
any silent error: 292 questions, two answers each: right 494, wrong 87, failed 3
  warned 88: right 35, wrong 53; not warned: right 459, wrong 34
  wrong: 15.0% of all shown, 6.9% without a warning, ratio 0.46 (95% interval 0.30 to 0.60); right answers warned about 7.1%: met
wrong in content: 292 questions, two answers each: right 494, wrong 87, failed 3
  warned 88: right 35, wrong 53; not warned: right 459, wrong 34
  wrong: 15.0% of all shown, 6.9% without a warning, ratio 0.46 (95% interval 0.30 to 0.60); right answers warned about 7.1%: met
RULE: passes
```

- **A warning on 88 of 581 answers (15%) catches 53 of the 87 silent errors.** Six in ten warned answers are wrong. Without a warning, 6.9% are.
- **In every one of the 44 questions with a warning at least one of the two answers is wrong:** in 35 one is right, in 9 neither. Two right answers never differed.
- **Both marks give the same figures** because on this set no silent error is only a label. A separate check agrees: with all text cells left out, none of the 87 becomes right.
- **Beside the rule:** after the plain question instead of the list, ratio 0.46 as well (97 wrong, 37 without a warning). On the first answers, before any second look, 0.41 (131 wrong, 41 without a warning), with 11.1% of the right answers warned about.

**What it does not show.** SQL only; one model. **Both runs were at temperature 0:** the two attempts differ only through the server's numerical noise (10 of the 292 first queries have the same text). A server that repeats itself exactly
would never give a warning, and a second attempt that is sampled on purpose is not tested here. The time per question doubles if every answer gets its second look; with looks only where the first answers differ it is 296 s against 244 s for one answer with its look,
and 8.6% instead of 6.9% are wrong without a warning (counted after the result, ratio 0.54). When both attempts make the same mistake there is no warning: 32 of the 34 (16 questions); for the other 2 the second attempt failed. On the practice questions the same count is weaker (ratio 0.74 for all silent errors, 0.59 for wrong content).
Why it passes here and missed in December is not tested: other questions, other data, and other steps before the comparison.
