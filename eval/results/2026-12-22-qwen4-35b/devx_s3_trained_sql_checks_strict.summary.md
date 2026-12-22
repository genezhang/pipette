# pipette-eval run devx_qwen4_35b_s3_trained_sql_checks_strict

- backend: `openai-compat`, model: `qwen4-35b-s3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql_checks_strict | devx | 977 | 55.3% | 15.6% | 28.3% | 0.8% | 1.334 | 2765.2 | 68.6 | tokens | 0 |

## trained_sql_checks_strict / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 25 | 21 | 12 | 1 |
| card_games | 126 | 52 | 23 | 48 | 3 |
| codebase_community | 116 | 61 | 30 | 25 | 0 |
| debit_card_specializing | 34 | 22 | 2 | 9 | 1 |
| european_football_2 | 78 | 52 | 4 | 21 | 1 |
| financial | 60 | 46 | 1 | 12 | 1 |
| formula_1 | 100 | 51 | 7 | 42 | 0 |
| student_club | 110 | 86 | 4 | 20 | 0 |
| superhero | 77 | 54 | 16 | 7 | 0 |
| thrombosis_prediction | 112 | 12 | 44 | 55 | 1 |
| toxicology | 105 | 79 | 0 | 26 | 0 |
