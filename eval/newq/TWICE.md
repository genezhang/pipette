# A warning when two answers differ: rule, written before the count

**Status:** 30 December 2026, agreed with the user. Uses saved answers only.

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
