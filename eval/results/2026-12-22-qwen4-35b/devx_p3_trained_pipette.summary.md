# pipette-eval run devx_qwen4_35b_p3_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | devx | 977 | 61.9% | 4.4% | 31.8% | 1.8% | 1.204 | 2845.9 | 47.5 | tokens | 0 |

## trained_pipette / devx by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 59 | 38 | 7 | 13 | 1 |
| card_games | 126 | 66 | 7 | 50 | 3 |
| codebase_community | 116 | 76 | 6 | 34 | 0 |
| debit_card_specializing | 34 | 18 | 1 | 15 | 0 |
| european_football_2 | 78 | 49 | 2 | 23 | 4 |
| financial | 60 | 44 | 1 | 14 | 1 |
| formula_1 | 100 | 46 | 7 | 44 | 3 |
| student_club | 110 | 84 | 3 | 20 | 3 |
| superhero | 77 | 62 | 4 | 11 | 0 |
| thrombosis_prediction | 112 | 51 | 3 | 55 | 3 |
| toxicology | 105 | 71 | 2 | 32 | 0 |
