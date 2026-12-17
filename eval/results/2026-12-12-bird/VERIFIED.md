# BIRD Mini-Dev scored against audited answers (2026-12-12)

The question file has 495 entries, two of them exact repeats (493 distinct questions); figures
"of 495" count entries, as the harness does.

## How the audited answers were made

161 questions (every one Fable 5.2 or Sonnet 5.5 missed in any arm) were judged blind from the
question, the gold query and the database: 68 gold wrong, 65 underdetermined, 28 gold ok. For the
133 flagged ones an agent that saw no model output wrote accepted answers: for a gold-wrong question
the corrected answer only, for an underdetermined one the gold answer plus the other defensible
readings (298 queries, all run). 7 entries with no stable answer (date-dependent, or unanswerable
from the data) are left out, leaving 488. `bird/rescore_verified.py` re-scores stored records,
running a query again where the record kept only its first 50 rows. The accepted queries quote
benchmark text and are not committed.

## Scores

Total correct, at most three turns, one sample, on the same 488 entries:

| Model | Arm | Benchmark gold | Audited answers |
|---|---|---|---|
| Fable 5.2 | Pipette | 80.7% | 97.3% |
| Fable 5.2 | SQL | 78.9% | 96.9% |
| Fable 5.2 | Pipette + conventions (two samples) | 86.5%, 87.3% | 94.5%, 93.6% |
| Fable 5.2 | SQL + conventions | 84.4% | 94.3% |
| Sonnet 5.5 | Pipette | 78.7% | 92.2% |
| Sonnet 5.5 | SQL | 77.5% | 92.0% |
| Sonnet 5.5 | Pipette + conventions | 79.3% | 90.8% |
| Sonnet 5.5 | SQL + conventions | 75.8% | 89.5% |
| Sonnet 5.5 | Pipette + entity line (build v0t) | 76.6% | 92.0% |
| Sonnet 5.5 | SQL + entity line | 75.4% | 93.4% |
| Haiku 5.5 | Pipette | 67.4% | 83.2% |
| Haiku 5.5 | SQL | 68.4% | 84.0% |
| Haiku 5.5 | Pipette + conventions | 69.3% | 83.6% |
| Haiku 5.5 | SQL + conventions | 68.6% | 83.6% |
| Haiku 5.5 | Pipette + entity line (build v0t) | 65.4% | 82.8% |
| Haiku 5.5 | SQL + entity line | 65.8% | 82.8% |

An earlier version of this file gave audited figures 1.2 to 2.0 points lower: the script compared
the first 50 stored rows of an answer with a full accepted result.

Reading.
- Against audited answers the two languages are level on every model (differences of about a point
  are run-to-run noise at one sample).
- The three convention lines raise Fable's score against the benchmark's gold by about 6 points and
  lower it against audited answers by about 3. For Sonnet and Haiku they change little either way.
- The entity-counting line and Pipette's `text_order` check (which did not fire) show no effect.

Limits: one reader wrote each accepted answer; exact-value comparison rejects some correct ratio
answers; for ties only gold's row and the full tie set are accepted; Haiku's misses are audited only
where Fable or Sonnet also missed, so its audited score is understated relative to theirs; entries
every arm matched were never audited. The runs with an empty-result turn ask the model to reconsider
a single all-NULL row, which is the right answer on two entries (README, Known limitations).

## Second reader

A second agent, blind to the first verdicts and to every model answer, read 116 shuffled questions:
the 68 judged gold-wrong and 48 controls (28 judged ok, 20 never flagged), without being told the
mix, under a stricter rule (gold that follows an explicit Hint is not wrong; "wrong" needs a correct
query that returns something else).

| First reader | Second reader | Questions |
|---|---|---|
| gold wrong | gold wrong | 66 |
| gold wrong | underdetermined | 2 |
| gold ok | gold ok | 26 |
| gold ok | underdetermined | 2 |
| never flagged | gold ok | 20 |

63 entries are wrong by both readers and have a corrected answer whose result differs from gold's
on the database. If both readers are right about all 63, an answer set that is correct on them
matches at most 432 of 495 entries, 87.3%, of the benchmark's gold; counting only the 43 the second
reader rated high confidence, 91.3%. This is an estimate resting on two agent readers, not a proof,
and it ignores defects among entries nobody audited.
