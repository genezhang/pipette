# pipette-eval run livesql_test_base_pipette_conv

- backend: `openai-compat`, model: `base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | test | 201 | 0.5% | 0.5% | 11.9% | 87.1% | 2.91 | 22334.9 | 760.3 | tokens | 2 |

## pipette_conv / test by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| archeology_scan | 10 | 0 | 0 | 0 | 10 |
| cross_border | 20 | 0 | 0 | 3 | 17 |
| crypto_exchange | 20 | 0 | 0 | 2 | 18 |
| fake_account | 24 | 0 | 0 | 7 | 17 |
| hulushows | 20 | 0 | 1 | 3 | 16 |
| insider_trading | 21 | 1 | 0 | 1 | 19 |
| mental_health | 20 | 0 | 0 | 0 | 20 |
| organ_transplant | 19 | 0 | 0 | 3 | 16 |
| reverse_logistics | 20 | 0 | 0 | 3 | 17 |
| robot_fault_prediction | 10 | 0 | 0 | 0 | 10 |
| virtual_idol | 17 | 0 | 0 | 2 | 15 |
