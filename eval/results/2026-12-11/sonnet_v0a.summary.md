# pipette-eval run sonnet_v0a

- backend: `claude-cli`, model: `claude-sonnet-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=pipette_eval)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_raw | traps | 63 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 3903.8 | 237.7 | tokens | 0 |
| sql_raw | ordinary | 59 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 3892.1 | 171.9 | tokens | 0 |
| sql_checklist | traps | 63 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 4803.8 | 271.6 | tokens | 0 |
| sql_checklist | ordinary | 59 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 4792.1 | 198.1 | tokens | 0 |
| pipette | traps | 63 | 77.8% | 20.6% | 0.0% | 1.6% | 1.254 | 7736.0 | 875.0 | tokens | 0 |
| pipette | ordinary | 59 | 79.7% | 20.3% | 0.0% | 0.0% | 1.254 | 7712.7 | 516.9 | tokens | 0 |

## sql_raw / traps by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| anti_join | 3 | 3 | 0 | 0 | 0 |
| boolean_precedence | 1 | 1 | 0 | 0 | 0 |
| both_conditions | 1 | 1 | 0 | 0 | 0 |
| count_after_left_join | 2 | 2 | 0 | 0 | 0 |
| date_arithmetic | 1 | 1 | 0 | 0 | 0 |
| date_boundary | 3 | 3 | 0 | 0 | 0 |
| date_grouping | 1 | 1 | 0 | 0 | 0 |
| denominator | 2 | 2 | 0 | 0 | 0 |
| distinct_misuse | 3 | 3 | 0 | 0 | 0 |
| double_reference | 4 | 4 | 0 | 0 | 0 |
| fanout_single | 3 | 3 | 0 | 0 | 0 |
| fanout_two_children | 3 | 3 | 0 | 0 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 3 | 0 | 0 | 0 |
| latest_per_group | 3 | 3 | 0 | 0 | 0 |
| missing_groups_zero | 3 | 3 | 0 | 0 | 0 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 2 | 0 | 0 | 0 |
| null_comparison | 2 | 2 | 0 | 0 | 0 |
| null_group_key | 1 | 1 | 0 | 0 | 0 |
| null_ordering | 2 | 2 | 0 | 0 | 0 |
| open_interval | 2 | 2 | 0 | 0 | 0 |
| outer_join_filter | 2 | 2 | 0 | 0 | 0 |
| relational_division | 3 | 3 | 0 | 0 | 0 |
| self_reference | 2 | 2 | 0 | 0 | 0 |
| topn_ties | 4 | 4 | 0 | 0 | 0 |
| weighted_average | 2 | 2 | 0 | 0 | 0 |
| window_frame | 1 | 1 | 0 | 0 | 0 |

## sql_raw / ordinary by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| aggregate | 7 | 7 | 0 | 0 | 0 |
| date_filter | 3 | 3 | 0 | 0 | 0 |
| deep_join | 8 | 8 | 0 | 0 | 0 |
| filter_count | 6 | 6 | 0 | 0 | 0 |
| group_by | 7 | 7 | 0 | 0 | 0 |
| having | 3 | 3 | 0 | 0 | 0 |
| multi_join | 8 | 8 | 0 | 0 | 0 |
| single_join | 10 | 10 | 0 | 0 | 0 |
| subquery | 3 | 3 | 0 | 0 | 0 |
| top_n | 4 | 4 | 0 | 0 | 0 |

## sql_checklist / traps by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| anti_join | 3 | 3 | 0 | 0 | 0 |
| boolean_precedence | 1 | 1 | 0 | 0 | 0 |
| both_conditions | 1 | 1 | 0 | 0 | 0 |
| count_after_left_join | 2 | 2 | 0 | 0 | 0 |
| date_arithmetic | 1 | 1 | 0 | 0 | 0 |
| date_boundary | 3 | 3 | 0 | 0 | 0 |
| date_grouping | 1 | 1 | 0 | 0 | 0 |
| denominator | 2 | 2 | 0 | 0 | 0 |
| distinct_misuse | 3 | 3 | 0 | 0 | 0 |
| double_reference | 4 | 4 | 0 | 0 | 0 |
| fanout_single | 3 | 3 | 0 | 0 | 0 |
| fanout_two_children | 3 | 3 | 0 | 0 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 3 | 0 | 0 | 0 |
| latest_per_group | 3 | 3 | 0 | 0 | 0 |
| missing_groups_zero | 3 | 3 | 0 | 0 | 0 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 2 | 0 | 0 | 0 |
| null_comparison | 2 | 2 | 0 | 0 | 0 |
| null_group_key | 1 | 1 | 0 | 0 | 0 |
| null_ordering | 2 | 2 | 0 | 0 | 0 |
| open_interval | 2 | 2 | 0 | 0 | 0 |
| outer_join_filter | 2 | 2 | 0 | 0 | 0 |
| relational_division | 3 | 3 | 0 | 0 | 0 |
| self_reference | 2 | 2 | 0 | 0 | 0 |
| topn_ties | 4 | 4 | 0 | 0 | 0 |
| weighted_average | 2 | 2 | 0 | 0 | 0 |
| window_frame | 1 | 1 | 0 | 0 | 0 |

## sql_checklist / ordinary by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| aggregate | 7 | 7 | 0 | 0 | 0 |
| date_filter | 3 | 3 | 0 | 0 | 0 |
| deep_join | 8 | 8 | 0 | 0 | 0 |
| filter_count | 6 | 6 | 0 | 0 | 0 |
| group_by | 7 | 7 | 0 | 0 | 0 |
| having | 3 | 3 | 0 | 0 | 0 |
| multi_join | 8 | 8 | 0 | 0 | 0 |
| single_join | 10 | 10 | 0 | 0 | 0 |
| subquery | 3 | 3 | 0 | 0 | 0 |
| top_n | 4 | 4 | 0 | 0 | 0 |

## pipette / traps by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| anti_join | 3 | 3 | 0 | 0 | 0 |
| boolean_precedence | 1 | 1 | 0 | 0 | 0 |
| both_conditions | 1 | 1 | 0 | 0 | 0 |
| count_after_left_join | 2 | 2 | 0 | 0 | 0 |
| date_arithmetic | 1 | 1 | 0 | 0 | 0 |
| date_boundary | 3 | 3 | 0 | 0 | 0 |
| date_grouping | 1 | 1 | 0 | 0 | 0 |
| denominator | 2 | 1 | 1 | 0 | 0 |
| distinct_misuse | 3 | 3 | 0 | 0 | 0 |
| double_reference | 4 | 2 | 2 | 0 | 0 |
| fanout_single | 3 | 3 | 0 | 0 | 0 |
| fanout_two_children | 3 | 1 | 2 | 0 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 2 | 1 | 0 | 0 |
| latest_per_group | 3 | 2 | 1 | 0 | 0 |
| missing_groups_zero | 3 | 3 | 0 | 0 | 0 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 2 | 0 | 0 | 0 |
| null_comparison | 2 | 2 | 0 | 0 | 0 |
| null_group_key | 1 | 1 | 0 | 0 | 0 |
| null_ordering | 2 | 2 | 0 | 0 | 0 |
| open_interval | 2 | 2 | 0 | 0 | 0 |
| outer_join_filter | 2 | 1 | 0 | 0 | 1 |
| relational_division | 3 | 2 | 1 | 0 | 0 |
| self_reference | 2 | 0 | 2 | 0 | 0 |
| topn_ties | 4 | 4 | 0 | 0 | 0 |
| weighted_average | 2 | 0 | 2 | 0 | 0 |
| window_frame | 1 | 0 | 1 | 0 | 0 |

## pipette / ordinary by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| aggregate | 7 | 7 | 0 | 0 | 0 |
| date_filter | 3 | 3 | 0 | 0 | 0 |
| deep_join | 8 | 4 | 4 | 0 | 0 |
| filter_count | 6 | 6 | 0 | 0 | 0 |
| group_by | 7 | 7 | 0 | 0 | 0 |
| having | 3 | 3 | 0 | 0 | 0 |
| multi_join | 8 | 3 | 5 | 0 | 0 |
| single_join | 10 | 8 | 2 | 0 | 0 |
| subquery | 3 | 2 | 1 | 0 | 0 |
| top_n | 4 | 4 | 0 | 0 | 0 |
