# pipette-eval run devx_qwen4_35b_s3_trained_sql

- backend: `openai-compat`, model: `qwen4-35b-s3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | devx | 977 | 70.5% | 1.9% | 27.4% | 0.1% | 1.063 | 2098.7 | 52.3 | tokens | 0 |

## trained_sql / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 44 | 3 | 12 | 0 |
| card_games | 126 | 77 | 1 | 48 | 0 |
| codebase_community | 116 | 89 | 2 | 25 | 0 |
| debit_card_specializing | 34 | 21 | 2 | 11 | 0 |
| european_football_2 | 78 | 57 | 1 | 20 | 0 |
| financial | 60 | 47 | 0 | 13 | 0 |
| formula_1 | 100 | 56 | 3 | 41 | 0 |
| student_club | 110 | 89 | 3 | 17 | 1 |
| superhero | 77 | 69 | 2 | 6 | 0 |
| thrombosis_prediction | 112 | 61 | 2 | 49 | 0 |
| toxicology | 105 | 79 | 0 | 26 | 0 |
