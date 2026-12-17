# pipette-eval run bird_sonnet_full_v0p

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_fb | bird | 495 | 75.8% | 2.2% | 22.0% | 0.0% | 1.036 | 6181.5 | 481.5 | tokens | 0 |
| sql_fb | bird | 495 | 76.4% | 0.4% | 23.2% | 0.0% | 1.016 | 4211.2 | 402.5 | tokens | 0 |

## pipette_fb / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 23 | 0 | 7 | 0 |
| card_games | 50 | 34 | 4 | 12 | 0 |
| codebase_community | 47 | 35 | 2 | 10 | 0 |
| debit_card_specializing | 29 | 22 | 2 | 5 | 0 |
| european_football_2 | 51 | 44 | 0 | 7 | 0 |
| financial | 32 | 25 | 0 | 7 | 0 |
| formula_1 | 66 | 47 | 0 | 19 | 0 |
| student_club | 48 | 41 | 1 | 6 | 0 |
| superhero | 52 | 43 | 1 | 8 | 0 |
| thrombosis_prediction | 50 | 32 | 0 | 18 | 0 |
| toxicology | 40 | 29 | 1 | 10 | 0 |

## sql_fb / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 20 | 0 | 10 | 0 |
| card_games | 50 | 40 | 1 | 9 | 0 |
| codebase_community | 47 | 39 | 0 | 8 | 0 |
| debit_card_specializing | 29 | 22 | 1 | 6 | 0 |
| european_football_2 | 51 | 42 | 0 | 9 | 0 |
| financial | 32 | 25 | 0 | 7 | 0 |
| formula_1 | 66 | 46 | 0 | 20 | 0 |
| student_club | 48 | 42 | 0 | 6 | 0 |
| superhero | 52 | 43 | 0 | 9 | 0 |
| thrombosis_prediction | 50 | 30 | 0 | 20 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |
