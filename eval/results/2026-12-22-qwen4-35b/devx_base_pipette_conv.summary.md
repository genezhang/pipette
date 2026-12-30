# pipette-eval run devx_qwen4_35b_base_pipette_conv

- backend: `openai-compat`, model: `qwen4-35b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | devx | 977 | 48.4% | 16.1% | 30.5% | 5.0% | 1.46 | 5408.9 | 79.3 | tokens | 0 |

## pipette_conv / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 24 | 9 | 20 | 6 |
| card_games | 126 | 59 | 13 | 50 | 4 |
| codebase_community | 116 | 74 | 12 | 29 | 1 |
| debit_card_specializing | 34 | 11 | 7 | 13 | 3 |
| european_football_2 | 78 | 29 | 17 | 23 | 9 |
| financial | 60 | 31 | 14 | 10 | 5 |
| formula_1 | 100 | 43 | 13 | 42 | 2 |
| student_club | 110 | 64 | 24 | 21 | 1 |
| superhero | 77 | 50 | 19 | 7 | 1 |
| thrombosis_prediction | 112 | 31 | 20 | 51 | 10 |
| toxicology | 105 | 57 | 9 | 32 | 7 |
