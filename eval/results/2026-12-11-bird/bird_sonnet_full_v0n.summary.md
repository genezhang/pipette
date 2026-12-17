# pipette-eval run bird_sonnet_full_v0n

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 74.6% | 1.8% | 23.6% | 0.0% | 1.024 | 6039.9 | 483.3 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 23 | 0 | 7 | 0 |
| card_games | 50 | 35 | 1 | 14 | 0 |
| codebase_community | 47 | 35 | 1 | 11 | 0 |
| debit_card_specializing | 29 | 20 | 1 | 8 | 0 |
| european_football_2 | 51 | 44 | 0 | 7 | 0 |
| financial | 32 | 24 | 1 | 7 | 0 |
| formula_1 | 66 | 49 | 0 | 17 | 0 |
| student_club | 48 | 40 | 1 | 7 | 0 |
| superhero | 52 | 42 | 2 | 8 | 0 |
| thrombosis_prediction | 50 | 29 | 2 | 19 | 0 |
| toxicology | 40 | 28 | 0 | 12 | 0 |
