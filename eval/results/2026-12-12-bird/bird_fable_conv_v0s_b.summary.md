# pipette-eval run bird_fable_conv_v0s_b

- backend: `claude-cli`, model: `claude-fable-5-2`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | bird | 495 | 85.2% | 1.6% | 12.9% | 0.2% | 1.03 | 6326.8 | 220.9 | tokens | 0 |

## pipette_conv / bird by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| california_schools | 30 | 27 | 0 | 3 | 0 |
| card_games | 50 | 44 | 1 | 5 | 0 |
| codebase_community | 47 | 40 | 1 | 6 | 0 |
| debit_card_specializing | 29 | 26 | 1 | 2 | 0 |
| european_football_2 | 51 | 44 | 0 | 7 | 0 |
| financial | 32 | 29 | 0 | 3 | 0 |
| formula_1 | 66 | 52 | 2 | 12 | 0 |
| student_club | 48 | 45 | 0 | 3 | 0 |
| superhero | 52 | 49 | 1 | 2 | 0 |
| thrombosis_prediction | 50 | 35 | 2 | 12 | 1 |
| toxicology | 40 | 31 | 0 | 9 | 0 |
