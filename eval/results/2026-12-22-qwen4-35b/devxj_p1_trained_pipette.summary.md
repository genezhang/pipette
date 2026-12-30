# pipette-eval run devxj_qwen4_35b_p1_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p1`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx_json | 748 | 58.8% | 7.2% | 31.3% | 2.7% | 1.29 | 3310.1 | 53.3 | tokens | 0 |

## trained_pipette / devx_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 36 | 16 | 5 | 14 | 1 |
| card_games | 108 | 42 | 7 | 56 | 3 |
| codebase_community | 107 | 74 | 8 | 24 | 1 |
| debit_card_specializing | 27 | 14 | 1 | 12 | 0 |
| european_football_2 | 62 | 31 | 13 | 13 | 5 |
| financial | 55 | 37 | 5 | 12 | 1 |
| formula_1 | 94 | 45 | 8 | 39 | 2 |
| student_club | 104 | 81 | 3 | 16 | 4 |
| superhero | 71 | 62 | 4 | 5 | 0 |
| thrombosis_prediction | 84 | 38 | 0 | 43 | 3 |
