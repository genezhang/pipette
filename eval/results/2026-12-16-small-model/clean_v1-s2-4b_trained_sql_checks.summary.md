# pipette-eval run clean_v1-s2-4b_trained_sql_checks

- backend: `openai-compat`, model: `v1-s2-4b`
- max turns: 3, seed: 0, limit: None
- database: a local PostgreSQL 17 (dbname=pipette_eval)

Rates are over the questions that were scored; `harness err` counts questions where the model backend itself failed (not a model outcome; `--resume` retries them).

| arm | set | n | correct 1st try | correct after repair | wrong, silent | failed | mean turns | mean prompt | mean completion | unit | harness err |
|---|---|---|---|---|---|---|---|---|---|---|---|
| trained_sql_checks | traps | 63 | 69.8% | 1.6% | 22.2% | 6.3% | 1.19 | 1936.5 | 95.4 | tokens | 0 |
| trained_sql_checks | ordinary | 59 | 93.2% | 1.7% | 3.4% | 1.7% | 1.051 | 1665.7 | 49.7 | tokens | 0 |

## trained_sql_checks / traps by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| anti_join | 3 | 2 | 0 | 1 | 0 |
| boolean_precedence | 1 | 1 | 0 | 0 | 0 |
| both_conditions | 1 | 1 | 0 | 0 | 0 |
| count_after_left_join | 2 | 2 | 0 | 0 | 0 |
| date_arithmetic | 1 | 1 | 0 | 0 | 0 |
| date_boundary | 3 | 3 | 0 | 0 | 0 |
| date_grouping | 1 | 1 | 0 | 0 | 0 |
| denominator | 2 | 1 | 0 | 1 | 0 |
| distinct_misuse | 3 | 1 | 0 | 1 | 1 |
| double_reference | 4 | 4 | 0 | 0 | 0 |
| fanout_single | 3 | 2 | 0 | 0 | 1 |
| fanout_two_children | 3 | 3 | 0 | 0 | 0 |
| group_by_non_key | 1 | 1 | 0 | 0 | 0 |
| having_vs_where | 1 | 1 | 0 | 0 | 0 |
| integer_division | 3 | 3 | 0 | 0 | 0 |
| latest_per_group | 3 | 0 | 0 | 3 | 0 |
| missing_groups_zero | 3 | 0 | 0 | 1 | 2 |
| not_in_null | 2 | 2 | 0 | 0 | 0 |
| null_aggregate | 2 | 1 | 0 | 1 | 0 |
| null_comparison | 2 | 1 | 0 | 1 | 0 |
| null_group_key | 1 | 1 | 0 | 0 | 0 |
| null_ordering | 2 | 2 | 0 | 0 | 0 |
| open_interval | 2 | 2 | 0 | 0 | 0 |
| outer_join_filter | 2 | 1 | 1 | 0 | 0 |
| relational_division | 3 | 0 | 0 | 3 | 0 |
| self_reference | 2 | 2 | 0 | 0 | 0 |
| topn_ties | 4 | 2 | 0 | 2 | 0 |
| weighted_average | 2 | 2 | 0 | 0 | 0 |
| window_frame | 1 | 1 | 0 | 0 | 0 |

## trained_sql_checks / ordinary by category

| category | n | correct 1st try | correct after repair | wrong, silent | failed |
|---|---|---|---|---|---|
| aggregate | 7 | 7 | 0 | 0 | 0 |
| date_filter | 3 | 2 | 0 | 0 | 1 |
| deep_join | 8 | 7 | 1 | 0 | 0 |
| filter_count | 6 | 6 | 0 | 0 | 0 |
| group_by | 7 | 7 | 0 | 0 | 0 |
| having | 3 | 2 | 0 | 1 | 0 |
| multi_join | 8 | 7 | 0 | 1 | 0 |
| single_join | 10 | 10 | 0 | 0 | 0 |
| subquery | 3 | 3 | 0 | 0 | 0 |
| top_n | 4 | 4 | 0 | 0 | 0 |
