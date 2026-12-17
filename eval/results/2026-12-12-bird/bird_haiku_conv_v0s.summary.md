# pipette-eval run bird_haiku_conv_v0s

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | bird | 495 | 63.4% | 4.9% | 31.7% | 0.0% | 1.101 | 6837.4 | 701.2 | tokens | 0 |
| sql_conv | bird | 495 | 65.7% | 2.2% | 32.1% | 0.0% | 1.04 | 4479.3 | 449.1 | tokens | 0 |

## pipette_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 16 | 2 | 12 | 0 |
| card_games | 50 | 32 | 2 | 16 | 0 |
| codebase_community | 47 | 29 | 3 | 15 | 0 |
| debit_card_specializing | 29 | 17 | 1 | 11 | 0 |
| european_football_2 | 51 | 41 | 2 | 8 | 0 |
| financial | 32 | 21 | 0 | 11 | 0 |
| formula_1 | 66 | 35 | 3 | 28 | 0 |
| student_club | 48 | 33 | 4 | 11 | 0 |
| superhero | 52 | 42 | 4 | 6 | 0 |
| thrombosis_prediction | 50 | 25 | 2 | 23 | 0 |
| toxicology | 40 | 23 | 1 | 16 | 0 |

## sql_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 20 | 0 | 10 | 0 |
| card_games | 50 | 31 | 1 | 18 | 0 |
| codebase_community | 47 | 28 | 2 | 17 | 0 |
| debit_card_specializing | 29 | 18 | 2 | 9 | 0 |
| european_football_2 | 51 | 41 | 0 | 10 | 0 |
| financial | 32 | 21 | 0 | 11 | 0 |
| formula_1 | 66 | 37 | 2 | 27 | 0 |
| student_club | 48 | 36 | 2 | 10 | 0 |
| superhero | 52 | 42 | 2 | 8 | 0 |
| thrombosis_prediction | 50 | 26 | 0 | 24 | 0 |
| toxicology | 40 | 25 | 0 | 15 | 0 |
