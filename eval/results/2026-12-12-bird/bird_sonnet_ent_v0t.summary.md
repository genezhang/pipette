# pipette-eval run bird_sonnet_ent_v0t

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_ent | bird | 495 | 74.1% | 2.0% | 23.8% | 0.0% | 1.032 | 6226.2 | 489.2 | tokens | 0 |
| sql_ent | bird | 495 | 73.7% | 0.8% | 25.4% | 0.0% | 1.02 | 4302.9 | 409.9 | tokens | 0 |

## pipette_ent / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 23 | 0 | 7 | 0 |
| card_games | 50 | 37 | 0 | 13 | 0 |
| codebase_community | 47 | 37 | 1 | 9 | 0 |
| debit_card_specializing | 29 | 20 | 3 | 6 | 0 |
| european_football_2 | 51 | 42 | 0 | 9 | 0 |
| financial | 32 | 26 | 0 | 6 | 0 |
| formula_1 | 66 | 44 | 2 | 20 | 0 |
| student_club | 48 | 39 | 2 | 7 | 0 |
| superhero | 52 | 41 | 2 | 9 | 0 |
| thrombosis_prediction | 50 | 29 | 0 | 21 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |

## sql_ent / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 23 | 0 | 7 | 0 |
| card_games | 50 | 34 | 2 | 14 | 0 |
| codebase_community | 47 | 36 | 0 | 11 | 0 |
| debit_card_specializing | 29 | 20 | 2 | 7 | 0 |
| european_football_2 | 51 | 39 | 0 | 12 | 0 |
| financial | 32 | 22 | 0 | 10 | 0 |
| formula_1 | 66 | 47 | 0 | 19 | 0 |
| student_club | 48 | 42 | 0 | 6 | 0 |
| superhero | 52 | 45 | 0 | 7 | 0 |
| thrombosis_prediction | 50 | 29 | 0 | 21 | 0 |
| toxicology | 40 | 28 | 0 | 12 | 0 |
