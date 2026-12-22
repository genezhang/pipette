# pipette-eval run devxj_qwen4_35b_base_sql_conv

- backend: `openai-compat`, model: `qwen4-35b-base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_conv | devx_json | 748 | 60.3% | 6.2% | 33.6% | 0.0% | 1.189 | 2813.7 | 78.2 | tokens | 0 |

## sql_conv / devx_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 36 | 19 | 0 | 17 | 0 |
| card_games | 108 | 42 | 5 | 61 | 0 |
| codebase_community | 107 | 74 | 11 | 22 | 0 |
| debit_card_specializing | 27 | 13 | 3 | 11 | 0 |
| european_football_2 | 62 | 43 | 2 | 17 | 0 |
| financial | 55 | 39 | 3 | 13 | 0 |
| formula_1 | 94 | 42 | 8 | 44 | 0 |
| student_club | 104 | 80 | 8 | 16 | 0 |
| superhero | 71 | 64 | 3 | 4 | 0 |
| thrombosis_prediction | 84 | 35 | 3 | 46 | 0 |
