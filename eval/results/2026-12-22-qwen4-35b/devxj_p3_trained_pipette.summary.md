# pipette-eval run devxj_qwen4_35b_p3_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx_json | 748 | 62.2% | 6.2% | 28.3% | 3.3% | 1.231 | 3088.5 | 51.1 | tokens | 0 |

## trained_pipette / devx_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 36 | 20 | 1 | 14 | 1 |
| card_games | 108 | 52 | 7 | 46 | 3 |
| codebase_community | 107 | 74 | 6 | 26 | 1 |
| debit_card_specializing | 27 | 17 | 2 | 8 | 0 |
| european_football_2 | 62 | 37 | 8 | 15 | 2 |
| financial | 55 | 35 | 1 | 14 | 5 |
| formula_1 | 94 | 49 | 8 | 33 | 4 |
| student_club | 104 | 80 | 4 | 17 | 3 |
| superhero | 71 | 61 | 4 | 5 | 1 |
| thrombosis_prediction | 84 | 40 | 5 | 34 | 5 |
