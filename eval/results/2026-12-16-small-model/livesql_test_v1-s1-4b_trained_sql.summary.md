# pipette-eval run livesql_test_v1-s1-4b_trained_sql

- backend: `openai-compat`, model: `v1-s1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | test | 203 | 3.0% | 2.0% | 21.7% | 73.4% | 2.68 | 15436.4 | 853.0 | tokens | 0 |

## trained_sql / test by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| archeology_scan | 10 | 0 | 0 | 3 | 7 |
| cross_border | 20 | 1 | 0 | 8 | 11 |
| crypto_exchange | 20 | 1 | 1 | 1 | 17 |
| fake_account | 24 | 0 | 1 | 0 | 23 |
| hulushows | 20 | 2 | 0 | 7 | 11 |
| insider_trading | 21 | 2 | 1 | 3 | 15 |
| mental_health | 20 | 0 | 0 | 4 | 16 |
| organ_transplant | 19 | 0 | 0 | 6 | 13 |
| reverse_logistics | 20 | 0 | 0 | 2 | 18 |
| robot_fault_prediction | 10 | 0 | 0 | 6 | 4 |
| virtual_idol | 19 | 0 | 1 | 4 | 14 |
