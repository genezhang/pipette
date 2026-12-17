# pipette-eval run bird_fable_full_v0s

- backend: `claude-cli`, model: `claude-fable-5-2`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_fb | bird | 495 | 78.6% | 1.6% | 19.8% | 0.0% | 1.022 | 6091.9 | 199.6 | tokens | 0 |
| sql_fb | bird | 495 | 77.8% | 0.2% | 22.0% | 0.0% | 1.006 | 4174.3 | 153.4 | tokens | 0 |

## pipette_fb / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 23 | 0 | 7 | 0 |
| card_games | 50 | 42 | 1 | 7 | 0 |
| codebase_community | 47 | 36 | 1 | 10 | 0 |
| debit_card_specializing | 29 | 21 | 1 | 7 | 0 |
| european_football_2 | 51 | 42 | 0 | 9 | 0 |
| financial | 32 | 26 | 0 | 6 | 0 |
| formula_1 | 66 | 50 | 1 | 15 | 0 |
| student_club | 48 | 42 | 1 | 5 | 0 |
| superhero | 52 | 44 | 1 | 7 | 0 |
| thrombosis_prediction | 50 | 34 | 2 | 14 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |

## sql_fb / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 24 | 0 | 6 | 0 |
| card_games | 50 | 40 | 0 | 10 | 0 |
| codebase_community | 47 | 37 | 1 | 9 | 0 |
| debit_card_specializing | 29 | 21 | 0 | 8 | 0 |
| european_football_2 | 51 | 40 | 0 | 11 | 0 |
| financial | 32 | 26 | 0 | 6 | 0 |
| formula_1 | 66 | 49 | 0 | 17 | 0 |
| student_club | 48 | 43 | 0 | 5 | 0 |
| superhero | 52 | 45 | 0 | 7 | 0 |
| thrombosis_prediction | 50 | 31 | 0 | 19 | 0 |
| toxicology | 40 | 29 | 0 | 11 | 0 |
