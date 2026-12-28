# Statistics, rounding and lookups: settings and rules

Written on 28 December 2026, before the runs.

**1. First answers.** Qwen4-35B with thinking on, two runs, as in T2 arm P1, with two changes: the compiler with `median`, `percentile`, `corr`
and regression (branch `feat/statistics`), and instructions that list the statistics functions and say to round only in the last stage
(`prompts/pipette_stat.md`). The comparison is T2's P1 on the same questions. The compiler and the schema text also hold what was merged since T2.

- Statistics: `accounting-09 -16 -24 -36`, `sales-05 -13`, `inventory-26`. Right before: 6 of 14 (SQL 9).
- Rounding: `sales-15 -28 -34 -39`. Right before: 2 of 8 (SQL 4). Reported, too few for a rule.
- Control: 20 of the other 147, drawn with seed 28. Right before: 30 of 40 (SQL 27).

Keep the changes if at least 9 of 14 statistics answers are right and at least 27 of 40 controls. The functions were chosen after seeing these questions, so
this shows that the model finds and uses them, not how often they are needed.

**2. Lookups.** The four saved second looks (V2) whose program returns another number of columns than the first answer: `time-20`, `time-19` and
`accounting-10` in run 1, `inventory-08` in run 2. The model is told so and asked once which program is the answer (`prompts/other_columns.md`). Adopt the question if
both right first answers stand and the one mended answer (`inventory-08`) stays mended. Otherwise the agreed rule, the first answer stands, is
judged on the same four: it keeps two right answers and loses one mended.
