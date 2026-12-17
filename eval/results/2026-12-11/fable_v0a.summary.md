# pipette-eval run fable_v0a

- backend: `claude-cli`, model: `claude-fable-5-2`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=pipette_eval)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| sql_raw | traps | 63 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 3899.8 | 124.8 | tokens | 0 |
| sql_checklist | traps | 63 | 100.0% | 0.0% | 0.0% | 0.0% | 1.0 | 4799.8 | 132.3 | tokens | 0 |
| pipette | traps | 63 | 63.5% | 31.8% | 0.0% | 4.8% | 1.524 | 9871.0 | 467.9 | tokens | 0 |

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

## pipette / traps by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| anti_join | 3 | 2 | 1 | 0 | 0 |
| boolean_precedence | 1 | 1 | 0 | 0 | 0 |
| both_conditions | 1 | 1 | 0 | 0 | 0 |
| count_after_left_join | 2 | 2 | 0 | 0 | 0 |
| date_arithmetic | 1 | 1 | 0 | 0 | 0 |
| date_boundary | 3 | 3 | 0 | 0 | 0 |
| date_grouping | 1 | 1 | 0 | 0 | 0 |
| denominator | 2 | 2 | 0 | 0 | 0 |
| distinct_misuse | 3 | 2 | 1 | 0 | 0 |
| double_reference | 4 | 1 | 3 | 0 | 0 |
| fanout_single | 3 | 2 | 1 | 0 | 0 |
| fanout_two_children | 3 | 1 | 2 | 0 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 2 | 1 | 0 | 0 |
| latest_per_group | 3 | 2 | 0 | 0 | 1 |
| missing_groups_zero | 3 | 1 | 2 | 0 | 0 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 1 | 1 | 0 | 0 |
| null_comparison | 2 | 1 | 1 | 0 | 0 |
| null_group_key | 1 | 0 | 1 | 0 | 0 |
| null_ordering | 2 | 2 | 0 | 0 | 0 |
| open_interval | 2 | 2 | 0 | 0 | 0 |
| outer_join_filter | 2 | 1 | 1 | 0 | 0 |
| relational_division | 3 | 1 | 1 | 0 | 1 |
| self_reference | 2 | 0 | 1 | 0 | 1 |
| topn_ties | 4 | 4 | 0 | 0 | 0 |
| weighted_average | 2 | 0 | 2 | 0 | 0 |
| window_frame | 1 | 0 | 1 | 0 | 0 |
