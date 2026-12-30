# pipette-eval run livesql_dev_json_qwen4_35b_base_pipette_conv

- backend: `openai-compat`, model: `qwen4-35b-base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | dev_json | 208 | 11.5% | 14.4% | 50.0% | 24.0% | 2.163 | 15527.4 | 537.1 | tokens | 0 |

## pipette_conv / dev_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 2 | 1 | 13 | 2 |
| cybermarket_pattern | 20 | 7 | 5 | 6 | 2 |
| disaster_relief | 12 | 1 | 0 | 7 | 4 |
| exchange_traded_funds | 19 | 2 | 2 | 14 | 1 |
| households | 21 | 1 | 1 | 13 | 6 |
| labor_certification_applications | 19 | 3 | 1 | 9 | 6 |
| museum_artifact | 20 | 1 | 1 | 6 | 12 |
| planets_data | 19 | 2 | 5 | 9 | 3 |
| polar_equipment | 20 | 1 | 2 | 8 | 9 |
| solar_panel | 20 | 2 | 9 | 6 | 3 |
| sports_events | 20 | 2 | 3 | 13 | 2 |
