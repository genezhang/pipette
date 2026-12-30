# pipette-eval run devxj_qwen4_35b_s3_trained_sql

- backend: `openai-compat`, model: `qwen4-35b-s3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | devx_json | 748 | 64.3% | 2.3% | 33.0% | 0.4% | 1.127 | 2407.2 | 62.4 | tokens | 0 |

## trained_sql / devx_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 36 | 16 | 3 | 17 | 0 |
| card_games | 108 | 44 | 1 | 62 | 1 |
| codebase_community | 107 | 78 | 1 | 28 | 0 |
| debit_card_specializing | 27 | 17 | 0 | 10 | 0 |
| european_football_2 | 62 | 48 | 1 | 13 | 0 |
| financial | 55 | 39 | 4 | 11 | 1 |
| formula_1 | 94 | 51 | 3 | 40 | 0 |
| student_club | 104 | 86 | 1 | 17 | 0 |
| superhero | 71 | 64 | 2 | 5 | 0 |
| thrombosis_prediction | 84 | 38 | 1 | 44 | 1 |
