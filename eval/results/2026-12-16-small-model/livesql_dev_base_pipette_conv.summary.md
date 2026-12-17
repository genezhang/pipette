# pipette-eval run livesql_dev_base_pipette_conv

- backend: `openai-compat`, model: `base`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| pipette_conv | dev | 208 | 1.0% | 0.5% | 14.4% | 84.1% | 2.865 | 20308.6 | 605.5 | tokens | 0 |

## pipette_conv / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 0 | 0 | 2 | 16 |
| cybermarket_pattern | 20 | 1 | 1 | 5 | 13 |
| disaster_relief | 12 | 0 | 0 | 1 | 11 |
| exchange_traded_funds | 19 | 0 | 0 | 6 | 13 |
| households | 21 | 0 | 0 | 8 | 13 |
| labor_certification_applications | 19 | 0 | 0 | 1 | 18 |
| museum_artifact | 20 | 0 | 0 | 0 | 20 |
| planets_data | 19 | 0 | 0 | 3 | 16 |
| polar_equipment | 20 | 0 | 0 | 0 | 20 |
| solar_panel | 20 | 0 | 0 | 3 | 17 |
| sports_events | 20 | 1 | 0 | 1 | 18 |
