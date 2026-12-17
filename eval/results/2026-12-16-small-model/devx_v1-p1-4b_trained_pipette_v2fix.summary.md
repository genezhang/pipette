# pipette-eval run devx_v1-p1-4b_trained_pipette_v2fix

- backend: `openai-compat`, model: `v1-p1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx | 977 | 61.3% | 3.1% | 31.0% | 4.6% | 1.206 | 2806.7 | 59.9 | tokens | 0 |

## trained_pipette / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 37 | 2 | 18 | 2 |
| card_games | 126 | 63 | 8 | 46 | 9 |
| codebase_community | 116 | 73 | 2 | 33 | 8 |
| debit_card_specializing | 34 | 17 | 1 | 15 | 1 |
| european_football_2 | 78 | 52 | 1 | 20 | 5 |
| financial | 60 | 41 | 3 | 15 | 1 |
| formula_1 | 100 | 50 | 2 | 45 | 3 |
| student_club | 110 | 84 | 3 | 19 | 4 |
| superhero | 77 | 66 | 4 | 6 | 1 |
| thrombosis_prediction | 112 | 50 | 3 | 52 | 7 |
| toxicology | 105 | 66 | 1 | 34 | 4 |
