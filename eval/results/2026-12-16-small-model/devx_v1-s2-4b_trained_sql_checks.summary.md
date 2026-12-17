# pipette-eval run devx_v1-s2-4b_trained_sql_checks

- backend: `openai-compat`, model: `v1-s2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql_checks | devx | 977 | 63.5% | 3.1% | 30.6% | 2.9% | 1.179 | 2344.8 | 59.6 | tokens | 0 |

## trained_sql_checks / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 35 | 3 | 18 | 3 |
| card_games | 126 | 71 | 3 | 49 | 3 |
| codebase_community | 116 | 81 | 2 | 32 | 1 |
| debit_card_specializing | 34 | 21 | 1 | 12 | 0 |
| european_football_2 | 78 | 51 | 2 | 23 | 2 |
| financial | 60 | 40 | 0 | 20 | 0 |
| formula_1 | 100 | 47 | 7 | 42 | 4 |
| student_club | 110 | 82 | 5 | 18 | 5 |
| superhero | 77 | 66 | 3 | 7 | 1 |
| thrombosis_prediction | 112 | 53 | 3 | 48 | 8 |
| toxicology | 105 | 73 | 1 | 30 | 1 |
