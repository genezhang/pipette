# pipette-eval run livesql_test_base_sql_conv

- backend: `openai-compat`, model: `base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_conv | test | 203 | 4.4% | 1.5% | 21.7% | 72.4% | 2.66 | 16292.8 | 1134.1 | tokens | 0 |

## sql_conv / test by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| archeology_scan | 10 | 0 | 0 | 3 | 7 |
| cross_border | 20 | 1 | 0 | 5 | 14 |
| crypto_exchange | 20 | 1 | 0 | 3 | 16 |
| fake_account | 24 | 0 | 1 | 2 | 21 |
| hulushows | 20 | 5 | 0 | 5 | 10 |
| insider_trading | 21 | 2 | 0 | 2 | 17 |
| mental_health | 20 | 0 | 0 | 5 | 15 |
| organ_transplant | 19 | 0 | 0 | 7 | 12 |
| reverse_logistics | 20 | 0 | 1 | 6 | 13 |
| robot_fault_prediction | 10 | 0 | 0 | 4 | 6 |
| virtual_idol | 19 | 0 | 1 | 2 | 16 |
