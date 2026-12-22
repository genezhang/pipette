# pipette-eval run livesql_dev_qwen4_35b_s3_trained_sql_checks_strict

- backend: `openai-compat`, model: `qwen4-35b-s3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql_checks_strict | dev_json2 | 208 | 13.5% | 8.6% | 64.4% | 13.5% | 1.875 | 9927.0 | 495.9 | tokens | 0 |

## trained_sql_checks_strict / dev_json2 by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 3 | 2 | 11 | 2 |
| cybermarket_pattern | 20 | 7 | 2 | 11 | 0 |
| disaster_relief | 12 | 0 | 2 | 6 | 4 |
| exchange_traded_funds | 19 | 2 | 2 | 14 | 1 |
| households | 21 | 4 | 1 | 15 | 1 |
| labor_certification_applications | 19 | 3 | 0 | 15 | 1 |
| museum_artifact | 20 | 1 | 2 | 13 | 4 |
| planets_data | 19 | 1 | 2 | 9 | 7 |
| polar_equipment | 20 | 0 | 0 | 15 | 5 |
| solar_panel | 20 | 4 | 4 | 12 | 0 |
| sports_events | 20 | 3 | 1 | 13 | 3 |
