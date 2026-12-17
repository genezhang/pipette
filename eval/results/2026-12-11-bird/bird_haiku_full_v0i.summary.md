# pipette-eval run bird_haiku_full_v0i

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 65.2% | 2.0% | 32.7% | 0.0% | 1.042 | 5758.6 | 651.6 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 15 | 1 | 14 | 0 |
| card_games | 50 | 34 | 0 | 16 | 0 |
| codebase_community | 47 | 28 | 3 | 16 | 0 |
| debit_card_specializing | 29 | 18 | 1 | 10 | 0 |
| european_football_2 | 51 | 42 | 1 | 8 | 0 |
| financial | 32 | 20 | 0 | 12 | 0 |
| formula_1 | 66 | 37 | 0 | 29 | 0 |
| student_club | 48 | 35 | 0 | 13 | 0 |
| superhero | 52 | 40 | 3 | 9 | 0 |
| thrombosis_prediction | 50 | 28 | 1 | 21 | 0 |
| toxicology | 40 | 26 | 0 | 14 | 0 |
