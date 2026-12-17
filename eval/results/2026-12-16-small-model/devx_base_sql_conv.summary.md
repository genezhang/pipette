# pipette-eval run devx_base_sql_conv

- backend: `openai-compat`, model: `base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_conv | devx | 977 | 51.1% | 7.9% | 37.9% | 3.2% | 1.288 | 2826.9 | 74.6 | tokens | 0 |

## sql_conv / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 25 | 6 | 28 | 0 |
| card_games | 126 | 58 | 6 | 60 | 2 |
| codebase_community | 116 | 70 | 6 | 38 | 2 |
| debit_card_specializing | 34 | 18 | 1 | 15 | 0 |
| european_football_2 | 78 | 40 | 6 | 30 | 2 |
| financial | 60 | 35 | 1 | 24 | 0 |
| formula_1 | 100 | 39 | 7 | 50 | 4 |
| student_club | 110 | 61 | 17 | 28 | 4 |
| superhero | 77 | 53 | 8 | 13 | 3 |
| thrombosis_prediction | 112 | 48 | 12 | 39 | 13 |
| toxicology | 105 | 52 | 7 | 45 | 1 |
