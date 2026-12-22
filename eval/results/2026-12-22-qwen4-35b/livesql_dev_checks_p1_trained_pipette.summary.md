# pipette-eval run livesql_dev_checks_qwen4_35b_p1_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p1`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | dev_json2 | 208 | 18.3% | 7.2% | 46.2% | 28.4% | 1.971 | 11400.4 | 304.1 | tokens | 0 |

## trained_pipette / dev_json2 by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 4 | 1 | 8 | 5 |
| cybermarket_pattern | 20 | 9 | 0 | 9 | 2 |
| disaster_relief | 12 | 2 | 0 | 2 | 8 |
| exchange_traded_funds | 19 | 2 | 0 | 14 | 3 |
| households | 21 | 0 | 4 | 11 | 6 |
| labor_certification_applications | 19 | 2 | 1 | 12 | 4 |
| museum_artifact | 20 | 1 | 0 | 5 | 14 |
| planets_data | 19 | 2 | 3 | 9 | 5 |
| polar_equipment | 20 | 2 | 1 | 11 | 6 |
| solar_panel | 20 | 10 | 4 | 4 | 2 |
| sports_events | 20 | 4 | 1 | 11 | 4 |
