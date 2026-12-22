# pipette-eval run livesql_dev_qwen4_35b_base_sql_conv

- backend: `openai-compat`, model: `qwen4-35b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_conv | dev | 208 | 19.2% | 12.5% | 65.4% | 2.9% | 1.534 | 8273.2 | 470.3 | tokens | 0 |

## sql_conv / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 3 | 2 | 13 | 0 |
| cybermarket_pattern | 20 | 10 | 1 | 9 | 0 |
| disaster_relief | 12 | 0 | 2 | 10 | 0 |
| exchange_traded_funds | 19 | 1 | 1 | 17 | 0 |
| households | 21 | 6 | 1 | 14 | 0 |
| labor_certification_applications | 19 | 4 | 1 | 13 | 1 |
| museum_artifact | 20 | 0 | 3 | 15 | 2 |
| planets_data | 19 | 5 | 4 | 10 | 0 |
| polar_equipment | 20 | 2 | 3 | 13 | 2 |
| solar_panel | 20 | 4 | 6 | 10 | 0 |
| sports_events | 20 | 5 | 2 | 12 | 1 |
