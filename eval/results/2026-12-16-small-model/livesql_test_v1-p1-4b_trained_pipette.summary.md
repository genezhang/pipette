# pipette-eval run livesql_test_v1-p1-4b_trained_pipette

- backend: `openai-compat`, model: `v1-p1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | test | 203 | 2.0% | 2.5% | 22.2% | 73.4% | 2.724 | 17065.4 | 462.9 | tokens | 0 |

## trained_pipette / test by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| archeology_scan | 10 | 0 | 0 | 0 | 10 |
| cross_border | 20 | 0 | 1 | 4 | 15 |
| crypto_exchange | 20 | 0 | 1 | 3 | 16 |
| fake_account | 24 | 0 | 2 | 9 | 13 |
| hulushows | 20 | 2 | 1 | 4 | 13 |
| insider_trading | 21 | 1 | 0 | 5 | 15 |
| mental_health | 20 | 0 | 0 | 2 | 18 |
| organ_transplant | 19 | 0 | 0 | 6 | 13 |
| reverse_logistics | 20 | 1 | 0 | 3 | 16 |
| robot_fault_prediction | 10 | 0 | 0 | 4 | 6 |
| virtual_idol | 19 | 0 | 0 | 5 | 14 |
