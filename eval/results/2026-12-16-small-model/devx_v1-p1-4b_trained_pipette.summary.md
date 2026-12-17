# pipette-eval run devx_v1-p1-4b_trained_pipette

- backend: `openai-compat`, model: `v1-p1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx | 977 | 59.0% | 4.1% | 30.6% | 6.3% | 1.251 | 3001.0 | 61.4 | tokens | 0 |

## trained_pipette / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 36 | 2 | 19 | 2 |
| card_games | 126 | 62 | 6 | 47 | 11 |
| codebase_community | 116 | 70 | 3 | 33 | 10 |
| debit_card_specializing | 34 | 17 | 1 | 15 | 1 |
| european_football_2 | 78 | 34 | 17 | 19 | 8 |
| financial | 60 | 41 | 1 | 16 | 2 |
| formula_1 | 100 | 49 | 2 | 42 | 7 |
| student_club | 110 | 84 | 1 | 19 | 6 |
| superhero | 77 | 66 | 3 | 6 | 2 |
| thrombosis_prediction | 112 | 50 | 3 | 51 | 8 |
| toxicology | 105 | 67 | 1 | 32 | 5 |
