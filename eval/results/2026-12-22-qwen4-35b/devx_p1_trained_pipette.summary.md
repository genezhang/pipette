# pipette-eval run devx_qwen4_35b_p1_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p1`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx | 977 | 61.7% | 5.4% | 29.6% | 3.3% | 1.218 | 2996.6 | 51.2 | tokens | 0 |

## trained_pipette / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 40 | 4 | 15 | 0 |
| card_games | 126 | 66 | 4 | 53 | 3 |
| codebase_community | 116 | 80 | 3 | 32 | 1 |
| debit_card_specializing | 34 | 21 | 2 | 10 | 1 |
| european_football_2 | 78 | 29 | 21 | 14 | 14 |
| financial | 60 | 44 | 4 | 10 | 2 |
| formula_1 | 100 | 52 | 3 | 42 | 3 |
| student_club | 110 | 81 | 4 | 23 | 2 |
| superhero | 77 | 66 | 2 | 8 | 1 |
| thrombosis_prediction | 112 | 56 | 3 | 52 | 1 |
| toxicology | 105 | 68 | 3 | 30 | 4 |
