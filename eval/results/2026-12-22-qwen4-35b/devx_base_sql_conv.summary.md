# pipette-eval run devx_qwen4_35b_base_sql_conv

- backend: `openai-compat`, model: `qwen4-35b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_conv | devx | 977 | 66.4% | 3.1% | 30.2% | 0.3% | 1.113 | 2443.6 | 64.6 | tokens | 0 |

## sql_conv / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 31 | 3 | 25 | 0 |
| card_games | 126 | 74 | 2 | 50 | 0 |
| codebase_community | 116 | 89 | 3 | 24 | 0 |
| debit_card_specializing | 34 | 17 | 4 | 13 | 0 |
| european_football_2 | 78 | 51 | 1 | 26 | 0 |
| financial | 60 | 46 | 0 | 14 | 0 |
| formula_1 | 100 | 53 | 6 | 39 | 2 |
| student_club | 110 | 83 | 5 | 22 | 0 |
| superhero | 77 | 71 | 1 | 5 | 0 |
| thrombosis_prediction | 112 | 57 | 4 | 50 | 1 |
| toxicology | 105 | 77 | 1 | 27 | 0 |
