# pipette-eval run bird_sonnet_full_v0f

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 71.1% | 3.6% | 25.1% | 0.2% | 1.073 | 5791.7 | 515.9 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 19 | 2 | 8 | 1 |
| card_games | 50 | 36 | 2 | 12 | 0 |
| codebase_community | 47 | 33 | 2 | 12 | 0 |
| debit_card_specializing | 29 | 20 | 1 | 8 | 0 |
| european_football_2 | 51 | 42 | 2 | 7 | 0 |
| financial | 32 | 21 | 2 | 9 | 0 |
| formula_1 | 66 | 42 | 3 | 21 | 0 |
| student_club | 48 | 41 | 1 | 6 | 0 |
| superhero | 52 | 39 | 2 | 11 | 0 |
| thrombosis_prediction | 50 | 30 | 1 | 19 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |
