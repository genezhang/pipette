# pipette-eval run bird_haiku_full_v0p

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_fb | bird | 495 | 62.6% | 4.2% | 33.1% | 0.0% | 1.081 | 6537.4 | 700.9 | tokens | 0 |
| sql_fb | bird | 495 | 65.9% | 1.8% | 32.3% | 0.0% | 1.03 | 4294.2 | 445.3 | tokens | 0 |

## pipette_fb / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 18 | 1 | 11 | 0 |
| card_games | 50 | 32 | 1 | 17 | 0 |
| codebase_community | 47 | 29 | 3 | 15 | 0 |
| debit_card_specializing | 29 | 17 | 2 | 10 | 0 |
| european_football_2 | 51 | 33 | 6 | 12 | 0 |
| financial | 32 | 20 | 0 | 12 | 0 |
| formula_1 | 66 | 36 | 3 | 27 | 0 |
| student_club | 48 | 33 | 1 | 14 | 0 |
| superhero | 52 | 40 | 4 | 8 | 0 |
| thrombosis_prediction | 50 | 27 | 0 | 23 | 0 |
| toxicology | 40 | 25 | 0 | 15 | 0 |

## sql_fb / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 18 | 0 | 12 | 0 |
| card_games | 50 | 32 | 0 | 18 | 0 |
| codebase_community | 47 | 29 | 3 | 15 | 0 |
| debit_card_specializing | 29 | 19 | 2 | 8 | 0 |
| european_football_2 | 51 | 39 | 0 | 12 | 0 |
| financial | 32 | 21 | 0 | 11 | 0 |
| formula_1 | 66 | 38 | 1 | 27 | 0 |
| student_club | 48 | 35 | 1 | 12 | 0 |
| superhero | 52 | 40 | 2 | 10 | 0 |
| thrombosis_prediction | 50 | 28 | 0 | 22 | 0 |
| toxicology | 40 | 27 | 0 | 13 | 0 |
