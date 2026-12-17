# pipette-eval run livesql_dev_base_sql_conv

- backend: `openai-compat`, model: `base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_conv | dev | 208 | 3.9% | 3.9% | 28.4% | 63.9% | 2.572 | 14543.0 | 970.6 | tokens | 0 |

## sql_conv / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 0 | 1 | 4 | 13 |
| cybermarket_pattern | 20 | 3 | 3 | 3 | 11 |
| disaster_relief | 12 | 0 | 0 | 3 | 9 |
| exchange_traded_funds | 19 | 0 | 0 | 15 | 4 |
| households | 21 | 2 | 1 | 7 | 11 |
| labor_certification_applications | 19 | 0 | 0 | 7 | 12 |
| museum_artifact | 20 | 0 | 0 | 1 | 19 |
| planets_data | 19 | 0 | 2 | 6 | 11 |
| polar_equipment | 20 | 0 | 0 | 0 | 20 |
| solar_panel | 20 | 2 | 1 | 7 | 10 |
| sports_events | 20 | 1 | 0 | 6 | 13 |
