# pipette-eval run livesql_test_v1-s2-4b_trained_sql_checks

- backend: `openai-compat`, model: `v1-s2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql_checks | test | 201 | 3.0% | 1.0% | 15.4% | 80.6% | 2.716 | 15226.1 | 529.3 | tokens | 2 |

## trained_sql_checks / test by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| archeology_scan | 10 | 0 | 0 | 1 | 9 |
| cross_border | 20 | 2 | 0 | 4 | 14 |
| crypto_exchange | 20 | 0 | 0 | 0 | 20 |
| fake_account | 24 | 0 | 1 | 1 | 22 |
| hulushows | 20 | 2 | 1 | 4 | 13 |
| insider_trading | 20 | 2 | 0 | 2 | 16 |
| mental_health | 20 | 0 | 0 | 3 | 17 |
| organ_transplant | 18 | 0 | 0 | 6 | 12 |
| reverse_logistics | 20 | 0 | 0 | 2 | 18 |
| robot_fault_prediction | 10 | 0 | 0 | 5 | 5 |
| virtual_idol | 19 | 0 | 0 | 3 | 16 |
