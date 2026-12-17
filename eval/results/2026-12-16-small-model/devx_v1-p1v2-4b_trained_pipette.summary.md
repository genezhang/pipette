# pipette-eval run devx_v1-p1v2-4b_trained_pipette

- backend: `openai-compat`, model: `v1-p1v2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx | 977 | 62.6% | 3.7% | 29.3% | 4.4% | 1.218 | 2829.5 | 61.4 | tokens | 0 |

## trained_pipette / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 37 | 3 | 16 | 3 |
| card_games | 126 | 62 | 6 | 52 | 6 |
| codebase_community | 116 | 75 | 7 | 34 | 0 |
| debit_card_specializing | 34 | 23 | 1 | 10 | 0 |
| european_football_2 | 78 | 52 | 1 | 22 | 3 |
| financial | 60 | 39 | 5 | 14 | 2 |
| formula_1 | 100 | 52 | 2 | 42 | 4 |
| student_club | 110 | 86 | 3 | 15 | 6 |
| superhero | 77 | 66 | 2 | 9 | 0 |
| thrombosis_prediction | 112 | 49 | 4 | 44 | 15 |
| toxicology | 105 | 71 | 2 | 28 | 4 |
