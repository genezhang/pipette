# pipette-eval run devx_v1-s1-4b_trained_sql

- backend: `openai-compat`, model: `v1-s1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | devx | 977 | 63.9% | 4.0% | 30.5% | 1.6% | 1.169 | 2353.6 | 59.1 | tokens | 0 |

## trained_sql / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 28 | 13 | 14 | 4 |
| card_games | 126 | 71 | 2 | 53 | 0 |
| codebase_community | 116 | 86 | 1 | 28 | 1 |
| debit_card_specializing | 34 | 22 | 1 | 11 | 0 |
| european_football_2 | 78 | 50 | 2 | 23 | 3 |
| financial | 60 | 42 | 2 | 15 | 1 |
| formula_1 | 100 | 45 | 7 | 46 | 2 |
| student_club | 110 | 83 | 6 | 21 | 0 |
| superhero | 77 | 67 | 1 | 9 | 0 |
| thrombosis_prediction | 112 | 58 | 2 | 48 | 4 |
| toxicology | 105 | 72 | 2 | 30 | 1 |
