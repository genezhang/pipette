# pipette-eval run bird_haiku_full_v0k

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 65.2% | 2.2% | 32.5% | 0.0% | 1.046 | 6000.6 | 678.4 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 17 | 1 | 12 | 0 |
| card_games | 50 | 33 | 0 | 17 | 0 |
| codebase_community | 47 | 30 | 2 | 15 | 0 |
| debit_card_specializing | 29 | 20 | 1 | 8 | 0 |
| european_football_2 | 51 | 39 | 3 | 9 | 0 |
| financial | 32 | 21 | 0 | 11 | 0 |
| formula_1 | 66 | 38 | 0 | 28 | 0 |
| student_club | 48 | 33 | 1 | 14 | 0 |
| superhero | 52 | 39 | 2 | 11 | 0 |
| thrombosis_prediction | 50 | 27 | 1 | 22 | 0 |
| toxicology | 40 | 26 | 0 | 14 | 0 |
