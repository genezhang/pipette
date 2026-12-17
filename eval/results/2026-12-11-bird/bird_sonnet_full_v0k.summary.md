# pipette-eval run bird_sonnet_full_v0k

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 76.2% | 1.8% | 22.0% | 0.0% | 1.032 | 5841.5 | 472.1 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 24 | 0 | 6 | 0 |
| card_games | 50 | 37 | 0 | 13 | 0 |
| codebase_community | 47 | 37 | 1 | 9 | 0 |
| debit_card_specializing | 29 | 21 | 0 | 8 | 0 |
| european_football_2 | 51 | 45 | 0 | 6 | 0 |
| financial | 32 | 23 | 1 | 8 | 0 |
| formula_1 | 66 | 49 | 0 | 17 | 0 |
| student_club | 48 | 42 | 1 | 5 | 0 |
| superhero | 52 | 40 | 4 | 8 | 0 |
| thrombosis_prediction | 50 | 31 | 0 | 19 | 0 |
| toxicology | 40 | 28 | 2 | 10 | 0 |
