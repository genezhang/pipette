# pipette-eval run haiku_v0a

- backend: `claude-cli`, model: `claude-haiku-5-5`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=pipette_eval)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_raw | traps | 63 | 95.2% | 0.0% | 4.8% | 0.0% | 1.0 | 3924.8 | 449.3 | tokens | 0 |
| sql_raw | ordinary | 59 | 98.3% | 0.0% | 1.7% | 0.0% | 1.0 | 3913.1 | 289.0 | tokens | 0 |
| sql_checklist | traps | 63 | 96.8% | 0.0% | 3.2% | 0.0% | 1.0 | 4824.8 | 469.9 | tokens | 0 |
| sql_checklist | ordinary | 59 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 4813.1 | 321.4 | tokens | 0 |
| pipette | traps | 63 | 68.2% | 15.9% | 12.7% | 3.2% | 1.365 | 8535.9 | 1345.5 | tokens | 0 |
| pipette | ordinary | 59 | 74.6% | 22.0% | 1.7% | 1.7% | 1.322 | 8182.0 | 897.1 | tokens | 0 |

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
| double_reference | 4 | 2 | 0 | 2 | 0 |
| fanout_single | 3 | 3 | 0 | 0 | 0 |
| fanout_two_children | 3 | 3 | 0 | 0 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 3 | 0 | 0 | 0 |
| latest_per_group | 3 | 3 | 0 | 0 | 0 |
| missing_groups_zero | 3 | 2 | 0 | 1 | 0 |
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
| top_n | 4 | 3 | 0 | 1 | 0 |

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
| double_reference | 4 | 2 | 0 | 2 | 0 |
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
| double_reference | 4 | 2 | 0 | 2 | 0 |
| fanout_single | 3 | 2 | 1 | 0 | 0 |
| fanout_two_children | 3 | 1 | 1 | 1 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 2 | 1 | 0 | 0 |
| latest_per_group | 3 | 1 | 0 | 1 | 1 |
| missing_groups_zero | 3 | 0 | 1 | 2 | 0 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 2 | 0 | 0 | 0 |
| null_comparison | 2 | 2 | 0 | 0 | 0 |
| null_group_key | 1 | 1 | 0 | 0 | 0 |
| null_ordering | 2 | 1 | 1 | 0 | 0 |
| open_interval | 2 | 2 | 0 | 0 | 0 |
| outer_join_filter | 2 | 1 | 1 | 0 | 0 |
| relational_division | 3 | 1 | 2 | 0 | 0 |
| self_reference | 2 | 0 | 1 | 0 | 1 |
| topn_ties | 4 | 3 | 0 | 1 | 0 |
| weighted_average | 2 | 2 | 0 | 0 | 0 |
| window_frame | 1 | 0 | 0 | 1 | 0 |

## pipette / ordinary by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| aggregate | 7 | 4 | 3 | 0 | 0 |
| date_filter | 3 | 3 | 0 | 0 | 0 |
| deep_join | 8 | 5 | 2 | 1 | 0 |
| filter_count | 6 | 6 | 0 | 0 | 0 |
| group_by | 7 | 7 | 0 | 0 | 0 |
| having | 3 | 3 | 0 | 0 | 0 |
| multi_join | 8 | 5 | 2 | 0 | 1 |
| single_join | 10 | 6 | 4 | 0 | 0 |
| subquery | 3 | 2 | 1 | 0 | 0 |
| top_n | 4 | 3 | 1 | 0 | 0 |
