# pipette-eval run clean_v1-p1v2-4b_trained_pipette

- backend: `openai-compat`, model: `v1-p1v2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=pipette_eval)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_pipette | traps | 63 | 79.4% | 4.8% | 12.7% | 3.2% | 1.111 | 2373.9 | 50.5 | tokens | 0 |
| trained_pipette | ordinary | 59 | 86.4% | 5.1% | 6.8% | 1.7% | 1.119 | 2377.6 | 38.7 | tokens | 0 |

## trained_pipette / traps by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| anti_join | 3 | 2 | 0 | 1 | 0 |
| boolean_precedence | 1 | 1 | 0 | 0 | 0 |
| both_conditions | 1 | 1 | 0 | 0 | 0 |
| count_after_left_join | 2 | 2 | 0 | 0 | 0 |
| date_arithmetic | 1 | 1 | 0 | 0 | 0 |
| date_boundary | 3 | 3 | 0 | 0 | 0 |
| date_grouping | 1 | 1 | 0 | 0 | 0 |
| denominator | 2 | 1 | 1 | 0 | 0 |
| distinct_misuse | 3 | 3 | 0 | 0 | 0 |
| double_reference | 4 | 4 | 0 | 0 | 0 |
| fanout_single | 3 | 2 | 1 | 0 | 0 |
| fanout_two_children | 3 | 1 | 0 | 2 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 3 | 0 | 0 | 0 |
| latest_per_group | 3 | 2 | 0 | 1 | 0 |
| missing_groups_zero | 3 | 1 | 0 | 0 | 2 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 1 | 0 | 1 | 0 |
| null_comparison | 2 | 2 | 0 | 0 | 0 |
| null_group_key | 1 | 1 | 0 | 0 | 0 |
| null_ordering | 2 | 2 | 0 | 0 | 0 |
| open_interval | 2 | 1 | 0 | 1 | 0 |
| outer_join_filter | 2 | 2 | 0 | 0 | 0 |
| relational_division | 3 | 2 | 0 | 1 | 0 |
| self_reference | 2 | 1 | 0 | 1 | 0 |
| topn_ties | 4 | 3 | 1 | 0 | 0 |
| weighted_average | 2 | 2 | 0 | 0 | 0 |
| window_frame | 1 | 1 | 0 | 0 | 0 |

## trained_pipette / ordinary by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| aggregate | 7 | 7 | 0 | 0 | 0 |
| date_filter | 3 | 2 | 1 | 0 | 0 |
| deep_join | 8 | 1 | 2 | 4 | 1 |
| filter_count | 6 | 6 | 0 | 0 | 0 |
| group_by | 7 | 7 | 0 | 0 | 0 |
| having | 3 | 3 | 0 | 0 | 0 |
| multi_join | 8 | 8 | 0 | 0 | 0 |
| single_join | 10 | 10 | 0 | 0 | 0 |
| subquery | 3 | 3 | 0 | 0 | 0 |
| top_n | 4 | 4 | 0 | 0 | 0 |
