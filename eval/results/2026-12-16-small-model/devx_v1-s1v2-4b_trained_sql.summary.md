# pipette-eval run devx_v1-s1v2-4b_trained_sql

- backend: `openai-compat`, model: `v1-s1v2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | devx | 977 | 64.3% | 2.2% | 29.8% | 3.7% | 1.18 | 2327.3 | 60.0 | tokens | 0 |

## trained_sql / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 37 | 5 | 16 | 1 |
| card_games | 126 | 75 | 1 | 47 | 3 |
| codebase_community | 116 | 83 | 1 | 30 | 2 |
| debit_card_specializing | 34 | 23 | 2 | 9 | 0 |
| european_football_2 | 78 | 50 | 0 | 25 | 3 |
| financial | 60 | 34 | 3 | 21 | 2 |
| formula_1 | 100 | 49 | 1 | 40 | 10 |
| student_club | 110 | 80 | 4 | 20 | 6 |
| superhero | 77 | 66 | 0 | 9 | 2 |
| thrombosis_prediction | 112 | 58 | 5 | 45 | 4 |
| toxicology | 105 | 73 | 0 | 29 | 3 |
