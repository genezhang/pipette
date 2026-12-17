# pipette-eval run devx_base_pipette_conv

- backend: `openai-compat`, model: `base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | devx | 977 | 19.3% | 18.6% | 25.2% | 36.9% | 2.217 | 8313.2 | 156.3 | tokens | 0 |

## pipette_conv / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 10 | 5 | 14 | 30 |
| card_games | 126 | 20 | 29 | 40 | 37 |
| codebase_community | 116 | 28 | 23 | 41 | 24 |
| debit_card_specializing | 34 | 2 | 6 | 13 | 13 |
| european_football_2 | 78 | 13 | 15 | 14 | 36 |
| financial | 60 | 7 | 15 | 15 | 23 |
| formula_1 | 100 | 9 | 13 | 31 | 47 |
| student_club | 110 | 38 | 24 | 21 | 27 |
| superhero | 77 | 26 | 18 | 10 | 23 |
| thrombosis_prediction | 112 | 9 | 14 | 21 | 68 |
| toxicology | 105 | 27 | 20 | 26 | 32 |
