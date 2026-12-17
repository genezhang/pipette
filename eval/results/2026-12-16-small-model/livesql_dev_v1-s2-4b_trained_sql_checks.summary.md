# pipette-eval run livesql_dev_v1-s2-4b_trained_sql_checks

- backend: `openai-compat`, model: `v1-s2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql_checks | dev | 205 | 4.9% | 1.0% | 21.5% | 72.7% | 2.556 | 13463.2 | 486.8 | tokens | 3 |

## trained_sql_checks / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 2 | 0 | 1 | 15 |
| cybermarket_pattern | 20 | 2 | 0 | 4 | 14 |
| disaster_relief | 12 | 0 | 0 | 0 | 12 |
| exchange_traded_funds | 19 | 0 | 0 | 10 | 9 |
| households | 19 | 2 | 0 | 7 | 10 |
| labor_certification_applications | 19 | 0 | 0 | 7 | 12 |
| museum_artifact | 19 | 1 | 0 | 0 | 18 |
| planets_data | 19 | 0 | 0 | 3 | 16 |
| polar_equipment | 20 | 1 | 0 | 3 | 16 |
| solar_panel | 20 | 0 | 2 | 2 | 16 |
| sports_events | 20 | 2 | 0 | 7 | 11 |
