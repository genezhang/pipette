# What the BIRD misses are (Sonnet 5.5, Pipette, run bird_sonnet_full_v0l)

An independent agent read each of the 111 questions not answered correctly, with the gold query,
the model's query and, where cheap, both result sets. One reader's judgement; it checked the data
for 5 of the "gold wrong" cases and named 5 as soft calls.

| Cause | Questions | Plain SQL right |
|---|---|---|
| Gold does not answer the question as asked | 38 | 0 |
| Right information, another shape than gold chose | 25 | 1 |
| Question supports two readings | 33 | 4 |
| Model got the logic wrong | 11 | 3 |
| Attributable to Pipette | 4 | 3 |

Raw 384/495 = 77.6%. Without the 38 gold-wrong questions 84.0%; without shape and ambiguity too
96.2%. The exclusions were judged on Pipette's misses only, so they must not be used to compare
arms.

Pipette's four: a decimal literal against a `real` column (two; fixed), a needless `is not null`
before a descending take (prompt now says nulls sort last), and a to-one path inside an aggregate's
condition keeping rows with no link where an inner join drops them (left as is).

The two adjusted percentages remove only missed questions from the total; questions matched
against a flawed gold stay in, so both are biased upward. `results/2026-12-12-bird/VERIFIED.md`
scores against audited answers instead and supersedes them.
