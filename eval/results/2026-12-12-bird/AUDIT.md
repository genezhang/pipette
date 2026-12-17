# Blind audit of BIRD Mini-Dev gold answers (2026-12-12)

Agents judged 161 questions from the question, the gold query and the database only; none saw a
model's answer. Every verdict was checked with queries. The questions are every one Fable 5.2 or
Sonnet 5.5 missed in any arm of the runs listed in VERIFIED.md. `gold_audit.jsonl` has the verdicts
(ids only; the reasons quote benchmark text and are not committed).

| Verdict | Questions |
|---|---|
| gold_wrong: not a correct answer to the question as written | 68 |
| underdetermined: defensible, but the question does not fix it | 65 |
| gold_ok | 28 |

Misses by verdict, against the benchmark's own gold (total correct, at most three turns, one sample;
runs bird_fable_full_v0s, bird_sonnet_full_v0p, bird_haiku_full_v0p):

| Model | Arm | Questions | Correct | Misses | gold wrong | underdetermined | gold ok | not audited |
|---|---|---|---|---|---|---|---|---|
| Fable 5.2 | Pipette | 493 | 80.1% | 98 | 63 | 31 | 4 | 0 |
| Fable 5.2 | SQL | 493 | 77.9% | 109 | 66 | 38 | 5 | 0 |
| Sonnet 5.5 | Pipette | 493 | 77.9% | 109 | 57 | 42 | 10 | 0 |
| Sonnet 5.5 | SQL | 493 | 76.7% | 115 | 59 | 42 | 14 | 0 |
| Haiku 5.5 | Pipette | 493 | 66.7% | 164 | 64 | 48 | 14 | 38 |
| Haiku 5.5 | SQL | 493 | 67.5% | 160 | 61 | 52 | 17 | 30 |

Limits. One reader per question for the first pass (VERIFIED.md has a second reader for the
gold-wrong verdicts). Haiku's misses are audited only where Fable or Sonnet also missed. Questions
every arm answered "correctly" were not audited, so defects there are not counted.
