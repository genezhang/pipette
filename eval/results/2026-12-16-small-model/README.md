# Small-model runs, 2026-12-13 to 2026-12-16

Qwen3.5-4B, LoRA-trained on one epoch of teacher conversations (Sonnet 5.5) over BIRD train and
coverage questions; thinking off; temperature 0; at most 3 turns. Plan and arms:
`docs/design/pipette_small_model.md`. "Total" counts answers correct on the first try or after a
repair turn. v2 adds the compiler fixes of 2026-12-14 and each model's own repairs (one sampled
pass per model over the training questions). Pipette arms use the compiler of their row; the trained
arms see no language reference. Per-run summaries are in this directory; per-question records are not
committed, because they quote benchmark text.

The v1 P1 run with Qwen3.5's thinking mode left on by mistake (not trained that way) is excluded.

## Clean suite (122)

| Arm | First try | Total | Wrong, silent | Failed | Output tokens |
|---|---|---|---|---|---|
| base SQL (untrained) | 73.8% | 78.7% | 20.5% | 0.8% | 86 |
| S1 v1: SQL | 83.6% | 85.2% | 14.8% | 0.0% | 62 |
| S2 v1: SQL + checks | 81.1% | 82.8% | 13.1% | 4.1% | 73 |
| P1 v1: Pipette | 79.5% | 82.0% | 12.3% | 5.7% | 45 |
| P1 v1, fixed compiler | 84.4% | 86.9% | 9.8% | 3.3% | 43 |
| S1 v2: SQL | 83.6% | 83.6% | 14.8% | 1.6% | 60 |
| P1 v2: Pipette | 82.8% | 87.7% | 9.8% | 2.5% | 45 |

## BIRD dev without Mini-Dev (977)

| Arm | First try | Total | Wrong, silent | Failed | Output tokens |
|---|---|---|---|---|---|
| base SQL (untrained) | 51.1% | 59.0% | 37.9% | 3.2% | 75 |
| base Pipette + reference (untrained) | 19.3% | 38.0% | 25.2% | 36.8% | 156 |
| S1 v1: SQL | 63.9% | 67.9% | 30.5% | 1.6% | 59 |
| S2 v1: SQL + checks | 63.5% | 66.5% | 30.6% | 2.9% | 60 |
| P1 v1: Pipette | 59.0% | 63.1% | 30.6% | 6.3% | 61 |
| P1 v1, fixed compiler | 61.3% | 64.4% | 31.0% | 4.6% | 60 |
| S1 v2: SQL | 64.3% | 66.5% | 29.8% | 3.7% | 60 |
| P1 v2: Pipette | 62.6% | 66.3% | 29.3% | 4.4% | 61 |

## LiveSQLBench dev (208)

| Arm | First try | Total | Wrong, silent | Failed | Output tokens |
|---|---|---|---|---|---|
| base SQL (untrained) | 3.8% | 7.7% | 28.4% | 63.9% | 971 |
| base Pipette + reference (untrained) | 1.0% | 1.4% | 14.4% | 84.1% | 606 |
| S1 v1: SQL | 2.9% | 5.3% | 24.0% | 70.7% | 782 |
| S2 v1: SQL + checks | 4.8% | 5.8% | 21.2% | 71.6% | 584 |
| P1 v1: Pipette | 5.8% | 9.1% | 26.4% | 64.4% | 425 |
| P1 v1, fixed compiler | 5.8% | 10.1% | 28.8% | 61.1% | 512 |
| S1 v2: SQL | 5.8% | 6.2% | 26.0% | 67.8% | 504 |
| P1 v2: Pipette | 6.7% | 10.1% | 28.8% | 61.1% | 345 |

## LiveSQLBench test (203)

| Arm | First try | Total | Wrong, silent | Failed | Output tokens |
|---|---|---|---|---|---|
| base SQL (untrained) | 4.4% | 5.9% | 21.7% | 72.4% | 1134 |
| base Pipette + reference (untrained) | 0.5% | 1.0% | 11.8% | 86.2% | 828 |
| S1 v1: SQL | 3.0% | 4.9% | 21.7% | 73.4% | 853 |
| S2 v1: SQL + checks | 3.0% | 3.9% | 15.3% | 79.8% | 588 |
| P1 v1: Pipette | 2.0% | 4.4% | 22.2% | 73.4% | 463 |
| P1 v1, fixed compiler | 2.0% | 4.9% | 23.6% | 71.4% | 502 |
| S1 v2: SQL | 3.0% | 3.0% | 13.8% | 83.3% | 836 |
| P1 v2: Pipette | 2.0% | 5.4% | 23.6% | 70.9% | 393 |

## Paired comparisons (same questions; two-sided sign test)

| Set | Comparison | Only the first right | Only the second right | p |
|---|---|---|---|---|
| Clean suite | P1 v1 vs S1 v1 | 9 | 13 | 0.523 |
| Clean suite | P1 v1 fixed compiler vs P1 v1 | 7 | 1 | 0.070 |
| Clean suite | P1 v2 vs S1 v2 | 13 | 8 | 0.383 |
| Clean suite | P1 v2 vs P1 v1 fixed compiler | 8 | 7 | 1.000 |
| Clean suite | S1 v2 vs S1 v1 | 6 | 8 | 0.791 |
| BIRD dev without Mini-Dev | P1 v1 vs S1 v1 | 60 | 107 | 0.000 |
| BIRD dev without Mini-Dev | P1 v1 fixed compiler vs P1 v1 | 15 | 2 | 0.002 |
| BIRD dev without Mini-Dev | P1 v2 vs S1 v2 | 66 | 68 | 0.931 |
| BIRD dev without Mini-Dev | P1 v2 vs P1 v1 fixed compiler | 59 | 40 | 0.070 |
| BIRD dev without Mini-Dev | S1 v2 vs S1 v1 | 35 | 48 | 0.187 |
| LiveSQLBench dev | P1 v1 vs S1 v1 | 11 | 3 | 0.057 |
| LiveSQLBench dev | P1 v1 fixed compiler vs P1 v1 | 2 | 0 | 0.500 |
| LiveSQLBench dev | P1 v2 vs S1 v2 | 11 | 3 | 0.057 |
| LiveSQLBench dev | P1 v2 vs P1 v1 fixed compiler | 5 | 5 | 1.000 |
| LiveSQLBench dev | S1 v2 vs S1 v1 | 6 | 4 | 0.754 |
| LiveSQLBench test | P1 v1 vs S1 v1 | 5 | 6 | 1.000 |
| LiveSQLBench test | P1 v1 fixed compiler vs P1 v1 | 1 | 0 | 1.000 |
| LiveSQLBench test | P1 v2 vs S1 v2 | 9 | 4 | 0.267 |
| LiveSQLBench test | P1 v2 vs P1 v1 fixed compiler | 5 | 4 | 1.000 |
| LiveSQLBench test | S1 v2 vs S1 v1 | 0 | 4 | 0.125 |
