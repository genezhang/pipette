# Pilot plan

Written on 22 December 2026, before any model answered a question. It fixes what `docs/design/column_facts.md` §4 left open. Later
changes go at the end, with a date and a reason.

## The question

Is SQL that has been told the definitions still silently wrong often enough to build the rules? If not, writing definitions
down is enough and we stop.

## Questions

- 158 questions, all adapted from questions real users asked (EntSQL, Spider 2.0-lite, EHRSQL), drawn at random by
  `draw_sources.py`, by writers who saw only the databases' descriptions. None had to be written from nothing.
- Checkers, equally blind, found 153 clear as worded and 5 to be read in two ways, which were reworded. They marked 97 as *traps*:
  they wrote the likely wrong query, ran it, and its answer differs.
- Every answer is worked out twice, by different sessions that do not see each other's work. Where the two differ, the question is
  settled from its own words and the data, or dropped, before any model runs.

**The traps are lopsided.** By the mistake behind them:

| Mistake | Traps | In the main set |
|---|---|---|
| Days or months taken in UTC and not in the company's time zone | 47 | 15 |
| Draft or cancelled documents counted | 21 | 15 |
| Canadian and US dollars added together | 8 | 8 |
| A contact person shown in place of the shop | 5 | 5 |
| Units mixed (dozens and singles) | 5 | 5 |
| The first day without service taken as the last with it | 3 | 3 |
| Trial customers counted as paying | 2 | 2 |
| A moving average that starts without earlier days | 2 | 2 |
| Other | 4 | 4 |
| **Total** | **97** | **59** |

Three of the 47 (time-01, time-13, time-20) only show the right moment in the wrong zone. They stay in the 97 and are left out of the main set.

Half the traps are one mistake, partly because our data has a webshop that is busy in the evening. So **no mistake has more than 15
traps in the main set**, drawn with seed 20261223 from those left after dropped questions. That makes about 59 traps and not the
95 of the design. We do not add questions to reach 95 or to bring in mistakes our rules are aimed at. Several of those hardly
occur here (balances added up over time, a customer counted once per version), and the report will say so.

## Arms and runs

- **S0:** SQL with the schema (tables, columns, types, keys). **S1:** the same, with the databases' descriptions and a page of definitions. The
  definitions are written from the design documents and the descriptions by a session that has not seen the questions.
- Both are told that today is 31 May 2026 and which columns to return. Three turns; a database error is shown and can be repaired.
- Models: Sonnet 5.6 and Qwen4-35B, untrained. Each arm answers all 158 questions twice.

## Scoring

- An answer is *right*, *silently wrong* (rows came back and they differ), or *failed*. Row order counts only where a question asks for it.
- **The decision:** for each model, S1's share of silently wrong answers on the main set, averaged over the two runs. At 15% or more (9 of
  59) we go on for that model. If neither model reaches it, we stop.
- Reported beside it, and not used for the decision: all 97 traps, the 61 questions without a trap, each mistake by itself, and S0.
- A wrong answer that all runs share is checked against the reference once more by a session that is not told which is which. If the
  reference was at fault, it is corrected for every arm and listed here.

## What this cannot show

- The questions state what people often leave out ("confirmed orders", "before tax"), so real use has more room for mistakes. Questions that leave
  it open are scored apart.
- The data is generated and tidier than real books, and both companies are small.
- Writers, checkers and solvers are sessions of one model family, and may share blind spots.

## Later changes

**23 December 2026, after the results of both models: a third run, Qwen4-35B with thinking on.** Qwen4 reached the threshold with thinking off,
but most of its errors are not the ones the rules are aimed at (`RESULTS.md`), and many look like carelessness.

- S1 only, all 158 questions, twice. The questions, the prompt, the scoring, temperature 0 and the three turns are unchanged. Up to 16,000 tokens per turn
  in place of 4,000, since thinking counts towards them; an answer cut off there counts as it comes out.
- Four questions outside the main set were tried first, to see that thinking works. They are answered again in the run.
- The same threshold: S1 silently wrong on 15% or more of the main set, averaged over the two runs. Below it, definitions and thinking are enough
  for Qwen4 on these questions. At or above it, the wrong answers of the main set are again put under the causes listed in `RESULTS.md`, and
  only rules whose causes are still there are proposed.

**24 December 2026, before any run: tests T1 and T2 of `docs/design/catalog_definitions.md` §6.** The questions, scoring, temperature 0, three turns and token
limits are those of the runs they are compared with.

| Arm | Model writes | It is shown |
|---|---|---|
| S1 (done: `sonnet_r1/2`, `qwen4think_r1/2`) | SQL | the schema, then the two pages |
| **S2** (T1) | SQL | `pipette describe --lang sql` on a catalog holding the text of the two pages |
| **P0** (T2) | Pipette | `pipette describe`, catalog without text. The time zone and Odoo's UTC columns are declared |
| **P1** (T2) | Pipette | the same with the text |

- **Models:** Qwen4-35B with thinking on for all three, Sonnet 5.6 for S2. Two runs each, all 158 questions.
- **The text** is moved by two sessions that have not seen the questions or results, told to keep the wording. `join_text.py` lists every line of the
  pages with words the catalog lacks, and each is accounted for in `RESULTS.md`. The pages' statements on how times are stored and converted are left out, because `describe`
  writes its own from the declaration. The definitions become whole queries, in both languages, that are run against each other.
- **T1, over all 158 questions, averages of two runs.** S2 is *worse* than S1 with more than 7 more silently wrong answers for Qwen4, or more than 4 for
  Sonnet. Then `describe` prints the text in one block and we test again. Otherwise the catalog form stays, and every question that was right in both runs of S1 and
  silently wrong in both of S2 is read for text that was lost or misplaced.
- **T2 has no threshold.** Reported: right, silently wrong and failed for P0 and P1, main set and all, and beside them S1 and S2 of the same model.
- **Known differences between S1 and S2 besides the place of the text:** the tables are printed by another program (value lists and keys in other places, SQL
  types as in the file), and the time zone sentence says that today is `now()`, while the text and every question say 31 May 2026.
- The questions have been read closely since they were written, so neither test says how much definitions help on new ones.

**24 December 2026, during T2, after 19 answers of P0 run 1:** the order of the runs became P0 run 1, P1 run 1, P0 run 2, P1 run 2, so that both arms could be compared
early. Nothing else changed.
