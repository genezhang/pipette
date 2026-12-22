# pipette-eval run livesql_dev_checks_qwen4_35b_base_pipette_conv

- backend: `openai-compat`, model: `qwen4-35b-base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | dev_json2 | 208 | 11.5% | 17.3% | 42.3% | 28.8% | 2.173 | 15653.4 | 517.0 | tokens | 0 |

## pipette_conv / dev_json2 by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 2 | 3 | 11 | 2 |
| cybermarket_pattern | 20 | 7 | 5 | 7 | 1 |
| disaster_relief | 12 | 1 | 1 | 7 | 3 |
| exchange_traded_funds | 19 | 2 | 3 | 10 | 4 |
| households | 21 | 0 | 4 | 11 | 6 |
| labor_certification_applications | 19 | 3 | 0 | 11 | 5 |
| museum_artifact | 20 | 1 | 0 | 3 | 16 |
| planets_data | 19 | 1 | 6 | 9 | 3 |
| polar_equipment | 20 | 2 | 1 | 5 | 12 |
| solar_panel | 20 | 2 | 9 | 4 | 5 |
| sports_events | 20 | 3 | 4 | 10 | 3 |
