# pipette-eval run bird_fable_conv_v0s

- backend: `claude-cli`, model: `claude-fable-5-2`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | bird | 495 | 84.2% | 1.8% | 13.9% | 0.0% | 1.026 | 6294.7 | 225.7 | tokens | 0 |
| sql_conv | bird | 495 | 83.2% | 0.6% | 16.2% | 0.0% | 1.01 | 4327.9 | 162.1 | tokens | 0 |

## pipette_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 26 | 0 | 4 | 0 |
| card_games | 50 | 42 | 0 | 8 | 0 |
| codebase_community | 47 | 38 | 2 | 7 | 0 |
| debit_card_specializing | 29 | 24 | 1 | 4 | 0 |
| european_football_2 | 51 | 45 | 0 | 6 | 0 |
| financial | 32 | 29 | 0 | 3 | 0 |
| formula_1 | 66 | 54 | 2 | 10 | 0 |
| student_club | 48 | 44 | 1 | 3 | 0 |
| superhero | 52 | 49 | 1 | 2 | 0 |
| thrombosis_prediction | 50 | 35 | 2 | 13 | 0 |
| toxicology | 40 | 31 | 0 | 9 | 0 |

## sql_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 25 | 0 | 5 | 0 |
| card_games | 50 | 42 | 1 | 7 | 0 |
| codebase_community | 47 | 38 | 0 | 9 | 0 |
| debit_card_specializing | 29 | 25 | 1 | 3 | 0 |
| european_football_2 | 51 | 42 | 0 | 9 | 0 |
| financial | 32 | 28 | 0 | 4 | 0 |
| formula_1 | 66 | 53 | 1 | 12 | 0 |
| student_club | 48 | 45 | 0 | 3 | 0 |
| superhero | 52 | 49 | 0 | 3 | 0 |
| thrombosis_prediction | 50 | 34 | 0 | 16 | 0 |
| toxicology | 40 | 31 | 0 | 9 | 0 |
