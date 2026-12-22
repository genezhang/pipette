# pipette-eval run livesql_dev_qwen4_35b_p3_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p3`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | dev_json2 | 208 | 17.3% | 9.6% | 50.0% | 23.1% | 1.918 | 11014.6 | 260.3 | tokens | 0 |

## trained_pipette / dev_json2 by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 3 | 1 | 10 | 4 |
| cybermarket_pattern | 20 | 7 | 2 | 10 | 1 |
| disaster_relief | 12 | 2 | 0 | 3 | 7 |
| exchange_traded_funds | 19 | 2 | 1 | 11 | 5 |
| households | 21 | 0 | 2 | 14 | 5 |
| labor_certification_applications | 19 | 2 | 1 | 11 | 5 |
| museum_artifact | 20 | 1 | 0 | 8 | 11 |
| planets_data | 19 | 3 | 5 | 8 | 3 |
| polar_equipment | 20 | 2 | 1 | 13 | 4 |
| solar_panel | 20 | 9 | 5 | 4 | 2 |
| sports_events | 20 | 5 | 2 | 12 | 1 |
