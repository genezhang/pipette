# Pilot results

Rules: [PLAN.md](PLAN.md), written before any run. Question set `pilot.jsonl`, sha256 starting `3b1d5e2675ecc678`.

## In short

| Silently wrong on the main set (59), first and second run | S0 | S1 | Threshold (15%) |
|---|---|---|---|
| Sonnet 5.6 | 20, 19 | 3, 2 (4.2%) | not reached |
| Qwen4-35B, untrained | 55, 53 | 38, 38 (64.4%) | reached |

By the plan we go on for Qwen4-35B and not for Sonnet. But most of Qwen4's errors are not the ones the rules are aimed at: about 7 and 6 of the
59 are. See "What Qwen4 gets wrong".

## Sonnet 5.6 (22 December 2026)

**Below the threshold: S1 is silently wrong on 4.2% of the main set (3 and 2 of 59); going on needed 15%.**

Silently wrong, first and second run. "Numbers" leaves out answers whose numbers, dates and row count all match the reference and that differ
only in text cells (`not_paid` for "Not paid", "Goods / Hydration" for "Hydration", a product code for its name).

| Questions | S0, as planned | S0, numbers | S1, as planned | S1, numbers |
|---|---|---|---|---|
| Main set (59) | 20, 19 | 17, 16 | **3, 2** | 1, 0 |
| All traps (97) | 48, 47 | 44, 43 | 4, 5 | 1, 0 |
| No trap (61) | 7, 8 | 5, 5 | 2, 3 | 0, 0 |
| All (158) | 55, 55 | 49, 48 | 6, 8 | 1, 0 |

- No answer failed: every query ran within the three turns.
- "Numbers" was added after seeing the results, so it is not the planned score. The decision is the same under both.
- The one S1 answer with wrong numbers (sales-02, first run) took credit notes off the amounts invoiced.
- S0's wrong numbers are mostly the time zone: 39 of 49 and 39 of 48. Nothing in its prompt says that timestamps are in UTC, so it could not know.
  Without the time zone, 5 and 4 questions of the main set are left.
- Drafts, the second most common trap, caught S0 once in 21, and that was a label. The `state` columns list their values, and that was enough.

**Step done differently.** The plan has wrong answers shared by all runs checked again by a blind session. There are four
(accounting-22, inventory-01, inventory-11, inventory-15). In all four every number matches the reference, so a script settled them
and no session was used. They still count as wrong in the planned score.

**What it does not show.** The questions are worded exactly, the data is tidy, and balances added up over time or customers counted once per
version hardly occur. The definitions page fits the database closely; a real company's page may be missing, older or longer.

## Qwen4-35B, untrained (23 December 2026)

**Above the threshold: S1 is silently wrong on 64.4% of the main set (38 and 38 of 59).**

Silently wrong, first and second run, counted as for Sonnet:

| Questions | S0, as planned | S0, numbers | S1, as planned | S1, numbers |
|---|---|---|---|---|
| Main set (59) | 55, 53 | 54, 52 | **38, 38** | 33, 32 |
| All traps (97) | 87, 84 | 86, 83 | 60, 58 | 52, 50 |
| No trap (61) | 41, 42 | 37, 39 | 21, 24 | 21, 23 |
| All (158) | 128, 126 | 123, 122 | 81, 82 | 73, 73 |

- S0 failed on 4 and 6 questions, S1 on none. S1 is right on 77 and 76 of 158, S0 on 26 and 26.
- The definitions help a lot and are not enough. S1 is also wrong on 34% and 39% of the questions *without* a trap.
- Run with thinking off and temperature 0, as in our earlier Qwen4 evaluations. 5.3M prompt and 0.43M completion tokens; no backend errors.

### What Qwen4 gets wrong

Only 2 of the wrong S1 answers on the main set, in each run, are exactly the answer of the trap's own wrong query. So all main-set answers with
wrong numbers were read beside the reference (33 and 32) and put under their main cause. This was done after seeing the results, by one reader.

| Main cause | Run 1 | Run 2 |
|---|---|---|
| **Aimed at by the planned rules:** currency, units, time zone, bounds of a fiscal period | 7 | 6 |
| Amounts repeated by a join, the kind Pipette's `fanout` check refuses today | 2 | 2 |
| A condition of the question left out, mostly the sales channels it names | 4 | 5 |
| Wrong sign, such as credit notes left negative and then ranked | 3 | 4 |
| A moving average or a change from the month before that starts without the earlier rows | 3 | 3 |
| Other: wrong table or location, wrong logic, rounding, ties | 14 | 12 |
| **Total** | **33** | **32** |

- The first row is 12% and 10% of the main set, and an upper bound: two of its answers in run 1 (sales-30, sales-31) also leave out a condition.
- Typical of it: Canadian amounts multiplied by the exchange rate where the definitions say to divide (sales-11 and sales-31, both runs).
- Draft documents, the second most common trap, caused none of the errors read.

**Step done differently.** The blind re-check of answers wrong in all runs was not needed. Of the 62 questions with wrong numbers in at least one
and a wrong answer in both S1 runs, Sonnet had reached the reference answer for 61 by itself; the other (inventory-01) differs for Sonnet only in labels.

**What it does not show.** Whether Qwen4 would do better *with* the rules. It would have to write Pipette, which it does less well than SQL on
ordinary questions, or have them checked on its SQL. Nor does it show how it does with thinking on.
