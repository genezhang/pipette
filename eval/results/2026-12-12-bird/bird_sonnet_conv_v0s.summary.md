# pipette-eval run bird_sonnet_conv_v0s

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | bird | 495 | 75.3% | 3.2% | 21.4% | 0.0% | 1.048 | 6412.4 | 518.7 | tokens | 0 |
| sql_conv | bird | 495 | 73.5% | 1.6% | 24.9% | 0.0% | 1.022 | 4371.3 | 424.9 | tokens | 0 |

## pipette_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 24 | 0 | 6 | 0 |
| card_games | 50 | 36 | 0 | 14 | 0 |
| codebase_community | 47 | 36 | 2 | 9 | 0 |
| debit_card_specializing | 29 | 21 | 2 | 6 | 0 |
| european_football_2 | 51 | 45 | 0 | 6 | 0 |
| financial | 32 | 23 | 1 | 8 | 0 |
| formula_1 | 66 | 44 | 2 | 20 | 0 |
| student_club | 48 | 42 | 2 | 4 | 0 |
| superhero | 52 | 45 | 3 | 4 | 0 |
| thrombosis_prediction | 50 | 30 | 2 | 18 | 0 |
| toxicology | 40 | 27 | 2 | 11 | 0 |

## sql_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 19 | 0 | 11 | 0 |
| card_games | 50 | 37 | 1 | 12 | 0 |
| codebase_community | 47 | 36 | 2 | 9 | 0 |
| debit_card_specializing | 29 | 20 | 2 | 7 | 0 |
| european_football_2 | 51 | 40 | 0 | 11 | 0 |
| financial | 32 | 24 | 0 | 8 | 0 |
| formula_1 | 66 | 44 | 1 | 21 | 0 |
| student_club | 48 | 42 | 1 | 5 | 0 |
| superhero | 52 | 45 | 1 | 6 | 0 |
| thrombosis_prediction | 50 | 30 | 0 | 20 | 0 |
| toxicology | 40 | 27 | 0 | 13 | 0 |
