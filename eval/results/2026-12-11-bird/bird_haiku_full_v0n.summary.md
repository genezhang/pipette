# pipette-eval run bird_haiku_full_v0n

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 64.0% | 2.0% | 33.9% | 0.0% | 1.042 | 6235.9 | 680.6 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 17 | 1 | 12 | 0 |
| card_games | 50 | 31 | 0 | 19 | 0 |
| codebase_community | 47 | 30 | 1 | 16 | 0 |
| debit_card_specializing | 29 | 17 | 0 | 12 | 0 |
| european_football_2 | 51 | 38 | 4 | 9 | 0 |
| financial | 32 | 20 | 0 | 12 | 0 |
| formula_1 | 66 | 35 | 2 | 29 | 0 |
| student_club | 48 | 33 | 0 | 15 | 0 |
| superhero | 52 | 41 | 2 | 9 | 0 |
| thrombosis_prediction | 50 | 28 | 0 | 22 | 0 |
| toxicology | 40 | 27 | 0 | 13 | 0 |
