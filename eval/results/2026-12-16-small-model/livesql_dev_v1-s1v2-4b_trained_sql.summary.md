# pipette-eval run livesql_dev_v1-s1v2-4b_trained_sql

- backend: `openai-compat`, model: `v1-s1v2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | dev | 208 | 5.8% | 0.5% | 26.0% | 67.8% | 2.466 | 12838.4 | 503.8 | tokens | 0 |

## trained_sql / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 1 | 0 | 2 | 15 |
| cybermarket_pattern | 20 | 3 | 0 | 4 | 13 |
| disaster_relief | 12 | 0 | 0 | 1 | 11 |
| exchange_traded_funds | 19 | 0 | 0 | 13 | 6 |
| households | 21 | 2 | 0 | 6 | 13 |
| labor_certification_applications | 19 | 0 | 0 | 10 | 9 |
| museum_artifact | 20 | 1 | 0 | 2 | 17 |
| planets_data | 19 | 3 | 0 | 3 | 13 |
| polar_equipment | 20 | 1 | 0 | 4 | 15 |
| solar_panel | 20 | 0 | 1 | 2 | 17 |
| sports_events | 20 | 1 | 0 | 7 | 12 |
