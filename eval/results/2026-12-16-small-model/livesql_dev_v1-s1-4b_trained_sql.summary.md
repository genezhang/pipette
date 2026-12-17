# pipette-eval run livesql_dev_v1-s1-4b_trained_sql

- backend: `openai-compat`, model: `v1-s1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql | dev | 208 | 2.9% | 2.4% | 24.0% | 70.7% | 2.553 | 13547.4 | 782.1 | tokens | 0 |

## trained_sql / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 1 | 0 | 2 | 15 |
| cybermarket_pattern | 20 | 2 | 3 | 3 | 12 |
| disaster_relief | 12 | 0 | 0 | 0 | 12 |
| exchange_traded_funds | 19 | 0 | 0 | 13 | 6 |
| households | 21 | 2 | 0 | 5 | 14 |
| labor_certification_applications | 19 | 0 | 0 | 8 | 11 |
| museum_artifact | 20 | 0 | 0 | 1 | 19 |
| planets_data | 19 | 0 | 2 | 5 | 12 |
| polar_equipment | 20 | 0 | 0 | 4 | 16 |
| solar_panel | 20 | 0 | 0 | 3 | 17 |
| sports_events | 20 | 1 | 0 | 6 | 13 |
