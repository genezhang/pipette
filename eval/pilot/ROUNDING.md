# "Round only in the last stage", alone: settings and rule

Written on 28 December 2026, before the runs. In STATS.md this line was tested together with a list of functions; here it is the only difference.

- **Two arms, both fresh:** the current instructions (`prompts/pipette_now.md`) without and with the line (`prompts/pipette_round.md`). Same compiler (main, `2a23659`), same model and settings as in STATS.md.
- **Does it help?** `sales-15 -28 -34 -39`, six runs in each arm, 24 answers each. In the saved Pipette answers, every error known to come from early rounding is in three of these questions. None is known in the
  questions not used yet, so those cannot show a gain. This part measures whether the line works where rounding matters, not how often that is.
- **Does it hurt?** 40 of the 127 questions not used in STATS.md, one run in each arm: 20 drawn from the 56 where an earlier Pipette answer rounds before its last stage, 20 from the other 71 (seed 29).

**Rule:** the line goes into the instructions if it has at least 6 more right answers of 24 in the first part and at most 3 fewer right of 40 in the second. Right, wrong in content, labels only and failed are reported apart. No reruns of these questions if the rule is missed.

## Result (28 December 2026): passed, the line goes into the instructions

| | Without the line | With it | Needed |
|---|---|---|---|
| Rounding questions, right of 24 | 8 | 16 | at least 14 |
| – wrong in content / labels only / failed | 13 / 2 / 1 | 7 / 1 / 0 | |
| Unused questions, right of 40 | 21 | 24 | at least 18 |
| – wrong in content / labels only / failed | 14 / 5 / 0 | 10 / 4 / 2 | |

- By question, right of 6: `sales-15` 2 → 4, `sales-28` 4 → 6, `sales-39` 2 → 6, `sales-34` 0 → 0.
- `sales-34`: all six programs without the line rank by the rounded percentage and five have two shops in the wrong places; with it none. The answers stay wrong for other reasons: totals a cent off, because the order lines are booked rounded and the programs compute them again, or a contact's name in place of the shop's.
- Unused questions: 14 changed, 8 of them to right and 5 from right. That is noise in both directions; the 3 more are not a gain the test can claim. Of the 20 where an earlier answer rounded early, 8 → 12 are right; of the other 20, 13 → 12.
- The two failures with the line are not about rounding: a refused program for returns per product, and two replies with no program followed by a refused one.
- The 24 answers are six runs of four questions that were known to have this error, so this shows that the model follows the line, not how often it matters.
- Locked files unchanged after the run; 128 of 128 answers; the compiler was main before the top-N order (`2a23659`).
- "Right" is the lenient comparison (a number not rounded as asked is allowed). By the runner's strict outcome: 7 and 16 of 24, 15 and 17 of 40. The rule passes either way.
- An independent reviewer recomputed all counts from the records and confirmed them.
