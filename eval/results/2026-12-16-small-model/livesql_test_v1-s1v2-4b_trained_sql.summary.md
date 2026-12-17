# pipette-eval run livesql_test_v1-s1v2-4b_trained_sql

- backend: `openai-compat`, model: `v1-s1v2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | test | 203 | 3.0% | 0.0% | 13.8% | 83.2% | 2.744 | 15690.5 | 836.4 | tokens | 0 |

## trained_sql / test by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| archeology_scan | 10 | 0 | 0 | 3 | 7 |
| cross_border | 20 | 1 | 0 | 5 | 14 |
| crypto_exchange | 20 | 1 | 0 | 0 | 19 |
| fake_account | 24 | 0 | 0 | 0 | 24 |
| hulushows | 20 | 2 | 0 | 2 | 16 |
| insider_trading | 21 | 2 | 0 | 1 | 18 |
| mental_health | 20 | 0 | 0 | 4 | 16 |
| organ_transplant | 19 | 0 | 0 | 5 | 14 |
| reverse_logistics | 20 | 0 | 0 | 1 | 19 |
| robot_fault_prediction | 10 | 0 | 0 | 4 | 6 |
| virtual_idol | 19 | 0 | 0 | 3 | 16 |
