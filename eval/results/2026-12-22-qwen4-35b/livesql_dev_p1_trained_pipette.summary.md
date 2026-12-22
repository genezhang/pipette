# pipette-eval run livesql_dev_qwen4_35b_p1_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p1`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | dev | 208 | 11.5% | 7.2% | 34.6% | 46.6% | 2.308 | 13100.9 | 309.3 | tokens | 0 |

## trained_pipette / dev by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 2 | 1 | 6 | 9 |
| cybermarket_pattern | 20 | 8 | 0 | 7 | 5 |
| disaster_relief | 12 | 1 | 0 | 1 | 10 |
| exchange_traded_funds | 19 | 2 | 0 | 15 | 2 |
| households | 21 | 1 | 1 | 7 | 12 |
| labor_certification_applications | 19 | 2 | 2 | 10 | 5 |
| museum_artifact | 20 | 1 | 0 | 2 | 17 |
| planets_data | 19 | 0 | 3 | 9 | 7 |
| polar_equipment | 20 | 1 | 1 | 5 | 13 |
| solar_panel | 20 | 4 | 7 | 3 | 6 |
| sports_events | 20 | 2 | 0 | 7 | 11 |
