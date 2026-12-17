# BIRD Mini-Dev runs, 2026-12-11

Summaries only. The per-question records quote BIRD's questions and gold SQL (CC BY-SA 4.0)
and are not committed; `bird/setup_bird.py` and `bird/build_bird.py` rebuild the set.
495 of the 500 PostgreSQL-edition questions, one sample each, at most three turns.

| Run | Model | Arms | Pipette build |
|---|---|---|---|
| `bird_sonnet_full_v0d` | Sonnet 5.5 | sql_raw, pipette, pipette_lenient | first BIRD build, long prompt |
| `bird_sonnet_full_v0f`, `bird_haiku_full_v0f` | Sonnet 5.5, Haiku 5.5 | pipette_compact (Haiku: also sql_raw) | compact prompt, first round of removed rejections |
| `bird_sonnet_full_v0i`, `bird_haiku_full_v0i` | Sonnet 5.5, Haiku 5.5 | pipette_compact | after the second round and the branch review |
| `bird_*_full_v0k`, `v0n` | Sonnet 5.5, Haiku 5.5 | pipette_compact | with window functions (v0k); with `values`/`series` and `real` literals (v0n) |
| `bird_*_full_v0p` | Sonnet 5.5, Haiku 5.5 | pipette_fb, sql_fb | to-one navigation as joins; both arms get the empty-result turn |

Correct in total (first try + after repair):

| Model | sql_raw | pipette v0d | pipette_compact v0f | pipette_compact v0i |
|---|---|---|---|---|
| Sonnet 5.5 | 75.6% | 75.2% | 74.7% | 76.8% |
| Haiku 5.5 | 66.3% | - | 65.0% | 67.3% |

No difference between `sql_raw` and any Pipette arm is statistically significant at this size
(paired, v0i: Sonnet 13 questions SQL-only against 19 Pipette-only; Haiku 19 against 24).
