# pipette-eval run livesql_dev_qwen4_35b_base_pipette_conv

- backend: `openai-compat`, model: `qwen4-35b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | dev | 208 | 9.1% | 10.6% | 33.2% | 47.1% | 2.361 | 16990.1 | 612.8 | tokens | 0 |

## pipette_conv / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 1 | 1 | 6 | 10 |
| cybermarket_pattern | 20 | 5 | 5 | 4 | 6 |
| disaster_relief | 12 | 1 | 1 | 2 | 8 |
| exchange_traded_funds | 19 | 2 | 1 | 14 | 2 |
| households | 21 | 2 | 2 | 7 | 10 |
| labor_certification_applications | 19 | 2 | 1 | 11 | 5 |
| museum_artifact | 20 | 1 | 0 | 3 | 16 |
| planets_data | 19 | 2 | 2 | 6 | 9 |
| polar_equipment | 20 | 1 | 1 | 4 | 14 |
| solar_panel | 20 | 1 | 6 | 1 | 12 |
| sports_events | 20 | 1 | 2 | 11 | 6 |
