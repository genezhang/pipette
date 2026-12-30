# pipette-eval run livesql_dev_qwen4_35b_s3_trained_sql

- backend: `openai-compat`, model: `qwen4-35b-s3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | dev_json2 | 208 | 18.8% | 5.3% | 71.2% | 4.8% | 1.495 | 7747.8 | 420.0 | tokens | 0 |

## trained_sql / dev_json2 by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 5 | 1 | 12 | 0 |
| cybermarket_pattern | 20 | 10 | 0 | 9 | 1 |
| disaster_relief | 12 | 1 | 2 | 9 | 0 |
| exchange_traded_funds | 19 | 3 | 0 | 16 | 0 |
| households | 21 | 3 | 1 | 17 | 0 |
| labor_certification_applications | 19 | 3 | 0 | 16 | 0 |
| museum_artifact | 20 | 1 | 1 | 15 | 3 |
| planets_data | 19 | 4 | 1 | 12 | 2 |
| polar_equipment | 20 | 1 | 0 | 17 | 2 |
| solar_panel | 20 | 3 | 4 | 13 | 0 |
| sports_events | 20 | 5 | 1 | 12 | 2 |
