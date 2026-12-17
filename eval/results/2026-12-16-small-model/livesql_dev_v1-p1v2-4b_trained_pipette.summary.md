# pipette-eval run livesql_dev_v1-p1v2-4b_trained_pipette

- backend: `openai-compat`, model: `v1-p1v2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | dev | 208 | 6.7% | 3.4% | 28.8% | 61.1% | 2.452 | 13997.6 | 345.4 | tokens | 0 |

## trained_pipette / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 1 | 1 | 1 | 15 |
| cybermarket_pattern | 20 | 5 | 3 | 6 | 6 |
| disaster_relief | 12 | 1 | 0 | 0 | 11 |
| exchange_traded_funds | 19 | 0 | 0 | 13 | 6 |
| households | 21 | 0 | 1 | 6 | 14 |
| labor_certification_applications | 19 | 0 | 0 | 8 | 11 |
| museum_artifact | 20 | 1 | 0 | 0 | 19 |
| planets_data | 19 | 1 | 1 | 6 | 11 |
| polar_equipment | 20 | 1 | 0 | 7 | 12 |
| solar_panel | 20 | 2 | 1 | 4 | 13 |
| sports_events | 20 | 2 | 0 | 9 | 9 |
