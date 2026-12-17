# pipette-eval run bird_haiku_full_v0f

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_raw | bird | 495 | 66.1% | 0.2% | 33.7% | 0.0% | 1.004 | 4194.0 | 427.0 | tokens | 0 |
| pipette_compact | bird | 495 | 61.4% | 3.6% | 34.5% | 0.4% | 1.111 | 6013.8 | 717.4 | tokens | 0 |

## sql_raw / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 16 | 0 | 14 | 0 |
| card_games | 50 | 32 | 0 | 18 | 0 |
| codebase_community | 47 | 28 | 0 | 19 | 0 |
| debit_card_specializing | 29 | 19 | 0 | 10 | 0 |
| european_football_2 | 51 | 40 | 1 | 10 | 0 |
| financial | 32 | 19 | 0 | 13 | 0 |
| formula_1 | 66 | 38 | 0 | 28 | 0 |
| student_club | 48 | 35 | 0 | 13 | 0 |
| superhero | 52 | 43 | 0 | 9 | 0 |
| thrombosis_prediction | 50 | 29 | 0 | 21 | 0 |
| toxicology | 40 | 28 | 0 | 12 | 0 |

## pipette_compact / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 13 | 3 | 13 | 1 |
| card_games | 50 | 32 | 1 | 17 | 0 |
| codebase_community | 47 | 29 | 1 | 17 | 0 |
| debit_card_specializing | 29 | 17 | 1 | 11 | 0 |
| european_football_2 | 51 | 37 | 2 | 12 | 0 |
| financial | 32 | 18 | 0 | 14 | 0 |
| formula_1 | 66 | 36 | 2 | 28 | 0 |
| student_club | 48 | 32 | 2 | 14 | 0 |
| superhero | 52 | 40 | 1 | 10 | 1 |
| thrombosis_prediction | 50 | 28 | 1 | 21 | 0 |
| toxicology | 40 | 22 | 4 | 14 | 0 |
