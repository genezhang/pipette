# pipette-eval run bird_haiku_ent_v0t

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_ent | bird | 495 | 62.0% | 2.6% | 35.4% | 0.0% | 1.065 | 6472.8 | 680.5 | tokens | 0 |
| sql_ent | bird | 495 | 63.4% | 1.6% | 34.9% | 0.0% | 1.034 | 4400.8 | 471.6 | tokens | 0 |

## pipette_ent / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 17 | 0 | 13 | 0 |
| card_games | 50 | 31 | 1 | 18 | 0 |
| codebase_community | 47 | 28 | 1 | 18 | 0 |
| debit_card_specializing | 29 | 16 | 0 | 13 | 0 |
| european_football_2 | 51 | 38 | 2 | 11 | 0 |
| financial | 32 | 20 | 0 | 12 | 0 |
| formula_1 | 66 | 36 | 1 | 29 | 0 |
| student_club | 48 | 31 | 2 | 15 | 0 |
| superhero | 52 | 39 | 4 | 9 | 0 |
| thrombosis_prediction | 50 | 25 | 2 | 23 | 0 |
| toxicology | 40 | 26 | 0 | 14 | 0 |

## sql_ent / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 17 | 0 | 13 | 0 |
| card_games | 50 | 29 | 0 | 21 | 0 |
| codebase_community | 47 | 26 | 4 | 17 | 0 |
| debit_card_specializing | 29 | 18 | 0 | 11 | 0 |
| european_football_2 | 51 | 35 | 2 | 14 | 0 |
| financial | 32 | 19 | 0 | 13 | 0 |
| formula_1 | 66 | 37 | 1 | 28 | 0 |
| student_club | 48 | 36 | 0 | 12 | 0 |
| superhero | 52 | 42 | 1 | 9 | 0 |
| thrombosis_prediction | 50 | 29 | 0 | 21 | 0 |
| toxicology | 40 | 26 | 0 | 14 | 0 |
