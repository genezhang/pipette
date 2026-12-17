# pipette-eval run bird_sonnet_full_v0d

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_raw | bird | 495 | 75.6% | 0.0% | 24.4% | 0.0% | 1.0 | 4151.2 | 389.5 | tokens | 0 |
| pipette | bird | 495 | 68.7% | 6.5% | 24.9% | 0.0% | 1.119 | 7272.2 | 849.7 | tokens | 0 |
| pipette_lenient | bird | 495 | 71.9% | 2.2% | 25.9% | 0.0% | 1.042 | 6750.1 | 614.6 | tokens | 0 |

## sql_raw / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 19 | 0 | 11 | 0 |
| card_games | 50 | 37 | 0 | 13 | 0 |
| codebase_community | 47 | 38 | 0 | 9 | 0 |
| debit_card_specializing | 29 | 21 | 0 | 8 | 0 |
| european_football_2 | 51 | 41 | 0 | 10 | 0 |
| financial | 32 | 24 | 0 | 8 | 0 |
| formula_1 | 66 | 48 | 0 | 18 | 0 |
| student_club | 48 | 42 | 0 | 6 | 0 |
| superhero | 52 | 42 | 0 | 10 | 0 |
| thrombosis_prediction | 50 | 33 | 0 | 17 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |

## pipette / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 14 | 4 | 12 | 0 |
| card_games | 50 | 35 | 4 | 11 | 0 |
| codebase_community | 47 | 30 | 6 | 11 | 0 |
| debit_card_specializing | 29 | 21 | 0 | 8 | 0 |
| european_football_2 | 51 | 41 | 2 | 8 | 0 |
| financial | 32 | 21 | 2 | 9 | 0 |
| formula_1 | 66 | 45 | 2 | 19 | 0 |
| student_club | 48 | 37 | 4 | 7 | 0 |
| superhero | 52 | 40 | 4 | 8 | 0 |
| thrombosis_prediction | 50 | 32 | 1 | 17 | 0 |
| toxicology | 40 | 24 | 3 | 13 | 0 |

## pipette_lenient / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 18 | 2 | 10 | 0 |
| card_games | 50 | 35 | 0 | 15 | 0 |
| codebase_community | 47 | 36 | 1 | 10 | 0 |
| debit_card_specializing | 29 | 20 | 1 | 8 | 0 |
| european_football_2 | 51 | 43 | 0 | 8 | 0 |
| financial | 32 | 24 | 0 | 8 | 0 |
| formula_1 | 66 | 44 | 2 | 20 | 0 |
| student_club | 48 | 39 | 1 | 8 | 0 |
| superhero | 52 | 41 | 2 | 9 | 0 |
| thrombosis_prediction | 50 | 29 | 0 | 21 | 0 |
| toxicology | 40 | 27 | 2 | 11 | 0 |
