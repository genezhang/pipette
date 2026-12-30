# pipette-eval run devxj_qwen4_35b_base_pipette_conv

- backend: `openai-compat`, model: `qwen4-35b-base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | devx_json | 748 | 36.6% | 23.3% | 35.8% | 4.3% | 1.666 | 6482.9 | 114.9 | tokens | 0 |

## pipette_conv / devx_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 36 | 10 | 6 | 16 | 4 |
| card_games | 108 | 21 | 29 | 54 | 4 |
| codebase_community | 107 | 39 | 26 | 37 | 5 |
| debit_card_specializing | 27 | 5 | 8 | 13 | 1 |
| european_football_2 | 62 | 21 | 20 | 18 | 3 |
| financial | 55 | 13 | 20 | 18 | 4 |
| formula_1 | 94 | 38 | 12 | 41 | 3 |
| student_club | 104 | 57 | 22 | 23 | 2 |
| superhero | 71 | 48 | 16 | 6 | 1 |
| thrombosis_prediction | 84 | 22 | 15 | 42 | 5 |
