# pipette-eval run bird_sonnet_full_v0i

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_compact | bird | 495 | 75.3% | 1.4% | 23.2% | 0.0% | 1.022 | 5595.7 | 463.1 | tokens | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 20 | 0 | 10 | 0 |
| card_games | 50 | 38 | 0 | 12 | 0 |
| codebase_community | 47 | 35 | 2 | 10 | 0 |
| debit_card_specializing | 29 | 21 | 1 | 7 | 0 |
| european_football_2 | 51 | 44 | 0 | 7 | 0 |
| financial | 32 | 25 | 0 | 7 | 0 |
| formula_1 | 66 | 47 | 1 | 18 | 0 |
| student_club | 48 | 40 | 1 | 7 | 0 |
| superhero | 52 | 41 | 2 | 9 | 0 |
| thrombosis_prediction | 50 | 33 | 0 | 17 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |
