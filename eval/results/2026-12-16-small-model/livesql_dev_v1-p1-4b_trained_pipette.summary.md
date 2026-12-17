# pipette-eval run livesql_dev_v1-p1-4b_trained_pipette

- backend: `openai-compat`, model: `v1-p1-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | dev | 208 | 5.8% | 3.4% | 26.4% | 64.4% | 2.5 | 14184.4 | 424.8 | tokens | 0 |

## trained_pipette / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 1 | 0 | 3 | 14 |
| cybermarket_pattern | 20 | 4 | 3 | 6 | 7 |
| disaster_relief | 12 | 0 | 0 | 1 | 11 |
| exchange_traded_funds | 19 | 0 | 2 | 13 | 4 |
| households | 21 | 0 | 1 | 5 | 15 |
| labor_certification_applications | 19 | 1 | 0 | 8 | 10 |
| museum_artifact | 20 | 1 | 0 | 1 | 18 |
| planets_data | 19 | 1 | 0 | 4 | 14 |
| polar_equipment | 20 | 1 | 0 | 6 | 13 |
| solar_panel | 20 | 1 | 1 | 3 | 15 |
| sports_events | 20 | 2 | 0 | 5 | 13 |
