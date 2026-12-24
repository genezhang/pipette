# Pilot results

Rules: [PLAN.md](PLAN.md), written before any run. Question set `pilot.jsonl`, sha256 starting `3b1d5e2675ecc678`.

## In short

| Silently wrong on the main set (59), first and second run | S0 | S1 | Threshold (15%) |
|---|---|---|---|
| Sonnet 5.6 | 20, 19 | 3, 2 (4.2%) | not reached |
| Qwen4-35B, untrained, thinking off | 55, 53 | 38, 38 (64.4%) | reached |
| Qwen4-35B, untrained, thinking on | not run | 15, 16 (26.3%) | reached |

By the plan we go on for Qwen4-35B and not for Sonnet. But the threshold counts every kind of error, and few of Qwen4's are the ones the planned
rules are aimed at: about 7 and 6 of the 59 with thinking off, **none with thinking on**. So the plan's rule for the third run (propose only
rules whose causes are still there) leaves none of the planned rules to propose. See "What Qwen4 gets wrong" and "Thinking on".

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
ordinary questions, or have them checked on its SQL.

## Qwen4-35B, thinking on (23 December 2026)

**Above the threshold: S1 is silently wrong on 26.3% of the main set (15 and 16 of 59).** With thinking off it was 64.4%.

S1 only, planned in `PLAN.md` ("Later changes") before the run. Counted as above:

| Questions | Thinking off, as planned | off, numbers | Thinking on, as planned | on, numbers |
|---|---|---|---|---|
| Main set (59) | 38, 38 | 33, 32 | **15, 16** | 10, 9 |
| All traps (97) | 60, 58 | 52, 50 | 28, 30 | 18, 19 |
| No trap (61) | 21, 24 | 21, 23 | 10, 11 | 7, 5 |
| All (158) | 81, 82 | 73, 73 | 38, 41 | 25, 24 |

- Right on 120 and 117 of 158; with thinking off 77 and 76. Sonnet was right on 152 and 150.
- On the main set 24 questions stopped being silently wrong in each run, and 1 and 2 started (p < 0.001, sign test).
- No answer failed, none was cut off, no backend errors. 3.4M prompt and 0.50M completion tokens.
- An answer takes about 40 s in place of 16 s, and about 1,600 tokens in place of 530.
- sales-04 is counted wrong in both runs, and in both runs with thinking off, but it is right: two months have the same number of sales, the
  question does not say which comes first, and the scorer expects the reference's order. The planned score is left as it is; without it the main
  set has 14 and 15 (24.6%), and 37 and 37 with thinking off. Sonnet's main-set score is not affected.

### What is left

All main-set answers with wrong numbers were read beside the reference, by the same one reader, under the same causes:

| Main cause | Off, run 1 | Off, run 2 | On, run 1 | On, run 2 |
|---|---|---|---|---|
| **Aimed at by the planned rules:** currency, units, time zone, bounds of a fiscal period | 7 | 6 | **0** | **0** |
| Amounts repeated by a join | 2 | 2 | 0 | 0 |
| A condition of the question left out | 4 | 5 | 2 | 2 |
| Wrong sign | 3 | 4 | 1 | 2 |
| A moving average or a change from the month before that starts without the earlier rows | 3 | 3 | 1 | 2 |
| Other | 14 | 12 | 6 | 3 |
| **Total** | **33** | **32** | **10** | **9** |

- Condition left out: sales-02, inventory-09; sales-11, inventory-26. Sign: sales-11; accounting-14, sales-02. Earlier rows: subscriptions-23;
  accounting-09, subscriptions-23. Other: sales-28, -30, -39, inventory-13, -21, subscriptions-18; sales-34, -39, inventory-13.
- inventory-13 (both runs) and inventory-21 (run 1) return no rows at all.
- sales-39 gives exactly the answer of its trap's wrong query, but by another way: it converts the time zone correctly and then ranks by the
  rounded ratio.
- Outside the main set the answers with wrong numbers were read too (15 and 15). At most 1 and 3 are aimed at by the planned rules: the time zone
  left out in inventory-20 (run 1), sales-29 and sales-36 (run 2), and dollars given for Canadian dollars in accounting-08 (run 2).
- Of the answers that differ only in text (5 and 7 on the main set, sales-04 among them), 3 and 5 write the category's full path, "Goods /
  Hydration". The definitions page does not say which name to use.

**What it does not show.** The planned rules could still matter where definitions are missing or wrong: without them both models fail often. And the
questions have now been read closely, so a changed prompt or definitions page needs new questions to be tested fairly.

## T1: definitions in the catalog against the page (24 December 2026)

Rules and arms are in `PLAN.md`, written before any run. S1 is shown the two pages; S2 is shown `pipette describe --lang sql` on a catalog that holds
their text. **By the rule, the catalog form is not worse, for either model, and stays.**

| Silently wrong (run 1, run 2) | S1, page | S2, catalog | Average change | Worse if more than |
|---|---|---|---|---|
| Sonnet 5.6, all 158 | 6, 8 | 9, 7 | +1 | +4 |
| Qwen4-35B, thinking on, all 158 | 38, 41 | 43, 41 | +2.5 | +7 |
| Sonnet 5.6, main 59 | 3, 2 | 3, 1 | -0.5 | no limit set |
| Qwen4-35B, thinking on, main 59 | 15, 16 | 20, 18 | +3.5 | no limit set |

No query failed. The rule only catches a large loss. All of the changes but Sonnet's on the main set point the wrong way, and for Qwen4 nine
questions went from right in both runs to wrong in both while two went the other way (sign test on those eleven, p = 0.07). A small loss for Qwen4 is therefore not
ruled out.

**The questions right twice in S1 and silently wrong twice in S2** were read, by one reader, for text lost or misplaced. In none was a fact missing
from the catalog.

- **Sonnet (2):** accounting-24 guesses the account name "Clearwater Merchant" for "Clearwater Merchant Account" and gives zeros; inventory-10
  differs in a label only.
- **Qwen4 (9):**
  - A condition of the question left out: sales-06 and sales-18 (goods only), sales-37 (three named channels).
  - Rounded before subtracting, a cent off: sales-15.
  - A guessed exact name that matches nothing: time-11 ("Felsnadel Seile" for "Felsnadel Seile AG").
  - Other: accounting-03 (the opening balance left out; then the 30-day window cut by the filter), accounting-16 (only the account with a currency set; then dollars
    for Canadian dollars), inventory-22 (suppliers without receipts listed), time-14 (any move from a customer location instead of a return transfer).

**What the catalog text leaves out of the pages.** `join_text.py` lists every line with words the catalog lacks. They are: headings and table
markup; the words that joined two columns described in one table cell, now described one by one; and the statements on how times are stored and converted, left out on
purpose because `describe` writes its own. Three things differ in wording or use:

- On the Odoo page some definitions were formula fragments. The mover turned them into sentences, with the whole query beside each.
- The page mentions the orders' own `currency_rate`, which is not in the schema shown. SQL can use it, Pipette refuses it, so `booked_sales` in Pipette looks the rate up in
  `res_currency_rate`.
- `describe` says that today is `now()`; the text and the questions say 31 May 2026.
