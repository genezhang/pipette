# pipette-eval run livesql_dev_json_qwen4_35b_p1_trained_pipette

- backend: `openai-compat`, model: `qwen4-35b-p1`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=bird)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | dev_json | 208 | 18.3% | 6.7% | 48.6% | 26.4% | 1.938 | 11118.0 | 298.0 | tokens | 0 |

## trained_pipette / dev_json by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| cold_chain_pharma_compliance | 18 | 4 | 0 | 10 | 4 |
| cybermarket_pattern | 20 | 9 | 0 | 9 | 2 |
| disaster_relief | 12 | 2 | 0 | 4 | 6 |
| exchange_traded_funds | 19 | 2 | 1 | 14 | 2 |
| households | 21 | 1 | 4 | 12 | 4 |
| labor_certification_applications | 19 | 2 | 1 | 9 | 7 |
| museum_artifact | 20 | 1 | 0 | 7 | 12 |
| planets_data | 19 | 2 | 4 | 10 | 3 |
| polar_equipment | 20 | 2 | 0 | 12 | 6 |
| solar_panel | 20 | 9 | 4 | 3 | 4 |
| sports_events | 20 | 4 | 0 | 11 | 5 |
