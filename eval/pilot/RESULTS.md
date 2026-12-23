# Pilot results

Rules: [PLAN.md](PLAN.md), written before any run. Question set `pilot.jsonl`, sha256 starting `3b1d5e2675ecc678`.

## Sonnet 5.6 (22 December 2026)

**Below the threshold: S1 is silently wrong on 4.2% of the main set (3 and 2 of 59); going on needed 15%.** Qwen4-35B has not been run, so the
decision for the design as a whole is open.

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
