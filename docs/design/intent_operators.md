# Intent operators: what the evaluations say they should do

**Status:** agreed on 31 December 2026 (§8), nothing built yet. It makes `pipette.md` §6 concrete, builds on the definitions of `column_facts.md` §3, and replaces the order in which `pipette.md` §6.3 wanted to try operators.

**In short.** Models write correct structure in Pipette and in SQL. What goes wrong is meaning: a rule of the company's data they do not apply, or a condition they leave unsaid. So the first operators should not be shorter ways to write hard SQL. They should carry the company's logic,
and refuse to run while something that changes the answer is unsaid. Two pieces: **measures with required settings**, and **`figures`**, one source that puts several measures side by side.

## 1. What we learned

| | Finding | What it means for operators |
|---|---|---|
| L1 | As plain languages, Pipette and SQL are level: with three Claude models, and with a trained 4B model (66.3% and 66.5% on BIRD) | Better syntax alone does not make answers right |
| L2 | Of Pipette's 38 real errors on the practice questions, half left out one condition. Adding that condition alone made all 19 right in content | What is unsaid has to become visible **before** the query runs |
| L3 | Of 37 real errors on newer questions, SQL and Pipette together, 22 are about the data: a fact not known or used (12), till sales counted twice (6), a sign (4) | The logic has to be **in** the operator |
| L4 | Telling Qwen4 such facts in text did not help: with a longer page, 14 answers were mended and 13 others went wrong. A blind sheet of 33 rules would have been shown and named the mistake in 5 of 96 errors | Not more text |
| L5 | A note that named an unsaid choice after the answer cut left-out conditions from 19 to 2 where it applied, and led to no condition nobody asked for. On new questions such errors were rarer, and there was no clear gain | Naming the choice works. A company cannot know all of them in advance, so it must be cheap to add one |
| L6 | Two answers can share a misreading: 42 of 47 unwarned wrong answers came from pairs that agreed at once | Checking afterwards has limits. Force the choice while writing |
| L7 | False refusals cost turns and answers. The one for null links never caught a wrong answer and was removed | Refuse only what changes the answer, with the options in the message |
| L8 | "The five worst weeks, with ties": Pipette, which has the words for it, 4 of 4; SQL 1 of 4 | Intent words do work, on one question so far |
| L9 | Elsewhere, definitions gave the largest gain found (+17 to +23 points), and one semantic layer scored 98 to 100% on questions inside its model, by its vendor's own test of 11 questions, and 0% outside (survey S9) | Operators must mix freely with ordinary Pipette |

Retention, funnels, sessions and division, which `pipette.md` §6.3 wanted to try first, hardly occur in our questions, so today we could not tell whether they help. They stay in the plan (§7), each with questions of its own.

## 2. Measures with required settings

A measure is a named number the company has agreed on. The person who knows the data writes it once, in the catalog:

```
measure stock_on_hand
  says      "units on the shelf at the end of {on}"
  from      stock_move_line ...                       -- moves, own locations, units, Pacific days
  kind      balance                                   -- needs `on`; never added up over days
  unit      the product's own
  by        product (all that are stocked), category, site
  missing   0                                         -- no moves means none on the shelf
  requires  site: 'distribution center' | 'showroom' | 'in transit' | all

measure units_sold
  says      "units shipped to customers or sold at the till, less returns"
  kind      flow                                      -- needs `during`
  unit      the product's own
  by        product (all), category, channel, customer, day
  missing   0
  requires  channel, kind: goods | services | all
```

This is the definition of `column_facts.md` §3, extended by `by`, `missing` and `requires`; `also_called` and the preconditions of its rules stay. The shorter layout here is for reading, and one format is settled before building.

The model writes the name and the settings, never the logic:

```
figures stock_on_hand(on: date '2026-03-31', site: all) by product with empty
| take 5 by stock_on_hand asc ties: keep
```

- **An unsaid setting is refused, with the options:** `stock_on_hand needs site: 'distribution center', 'showroom', 'in transit' or all`. `all` is always allowed, but it has to be written. That is L2 and L6 in one word.
- **Few settings are required.** The author requires one when an answer differs a lot with it and people forget to say it. Every other dimension that is not mentioned is listed with the answer ("all categories"), not refused (L7). Goods or services is required for sales, because that is one of the conditions left out most (L2).
- **The kind decides how it may be combined,** by the rules of `column_facts.md` §2.1 and §2.5. A flow can be added up. A balance is taken on a day; summing it over days is refused, and its average over a period has to be asked for (`average during:` in place of `on:`; the spelling is settled when it is built). Averaging a ratio or adding up a distinct count gets a note, since both are sometimes meant. `unit` keeps feet and pieces, or two currencies, from being added. The author states all this once per measure.
- **An ambiguous word is refused with the list:** `revenue` gives booked, invoiced and in the books, each with its `says`.
- **The answer says what it is:** "Units on the shelf at the end of 31 March 2026, all sites, by product." A person can check that sentence against the question.
- **A miss is loud, and the way out is open.** An unknown name gives `not_modeled` and the nearest names. The result of `figures` is an ordinary relation: filter it, join it, continue with `|`. Whatever no measure covers is written in Pipette as today.

## 3. `figures`: several measures side by side

```
figures units_sold(during: month '2026-03', channel: all, kind: goods),
        stock_on_hand(on: date '2026-03-31', site: all)
  by product with empty
| filter units_sold > stock_on_hand
```

Orders against invoices, sales against stock, this year against last: each side has its own rows, and joining them repeats amounts or loses products that one side lacks. `figures` computes every measure alone, and lines them up by the `by` columns. In SQL the model has to write that itself each time.

**Products without a row.** "The five products with the least stock" is wrong if the ones that are sold out are missing, and "sales by product" may not want 200 zeros. So `by` lists a measure's whole range (all stocked products), and `missing` says what no row means: 0, or unknown. When some members have no row in any measure, the program has to say
`with empty` or `without empty`, and is refused otherwise, as with ties: only where it can change the answer.

**Different ranges.** Stock covers stocked products, sales cover services too. Outside its own range a measure has no value, not 0: a service has no stock. `with empty` adds the members of every measure's range. A value that is absent or unknown is a null like any other in Pipette: a filter, comparison or sort over it is refused until the program says what happens to those rows. A `figures` with more than one measure also names the members that lie outside one of the ranges.

Two options, both from errors we saw in the weekly and quarterly questions:

- **`compared to previous`** (or `year ago`) adds the earlier value and the change. The earlier period is fetched even when the program shows only later ones; one answer had filtered it out before comparing.
- **Unfinished periods have to be stated.** With `by month(day)`, `week` or `quarter`, or a `during` that is not over yet, the program says `with unfinished` or `without unfinished`; it is refused only if there is such a period. An unfinished period compared with a whole one gets a note, or the same number of days on both sides if the program asks for it. In that test all four answers listed an unfinished quarter among the completed ones. Leaving it out without a word would be the same mistake the other way round.

## 4. What is new here, honestly

- **Measures are not our invention.** LookML, dbt, Cube, Malloy and Databricks metric views have them. New, as far as our survey found: settings that must be stated, the refusal as a dialog with a model, and measures inside a full query language with its own checks.
- **SQL can go part of the way.** A view carries the logic. A PostgreSQL function such as `stock_on_hand(on_day, site)` even fails when an argument is missing. SQL does not know that a balance must not be summed or a ratio averaged, does not line measures up,
  does not say what the answer covers, and a function has to be installed in the database, where an analyst often may only read. **So the fair rival in the test is SQL with such functions, not plain SQL.**

## 5. Why this should help small models most

- **Less to know.** Today the practice prompt has 50,000 to 70,000 characters of tables and rules. With measures, most questions need a list of names with one line each. A model that never sees the company's data elsewhere can still use it.
- **Less to write.** Names, settings and `by` columns come from closed lists, so decoding can be restricted to them. Dates are the exception.
- **Training data without a teacher.** Programs can be generated from a catalog and are correct by construction. A local model only has to phrase the question, and a second one checks that the phrase leads back to the program. Generated over many invented catalogs, this teaches *how to use a catalog*, not one company.
  A company would then bring its own, and nothing leaves its machines.

All three are expectations. Step 3 tests the first; the views trial of step 1 does not, since it keeps all tables and rules in the prompt and runs only Qwen4-35B.

## 6. Order of work

| Step | What | Go on if |
|---|---|---|
| 1 | Views trial, already queued: nine views with the logic, no settings, SQL and Pipette, 196 practice questions (`eval/newq/CONCEPTS.md`) | the result for Pipette decides, by the rule written there. With *no gain*, §2 is reconsidered before building; with *unclear*, the answers that used a view are read first |
| 2 | Build `measure`, `requires`, `kind` and `figures` for about ten measures on the practice company | the measures give the same figures as the definitions page |
| 3 | Compare on the practice questions: Pipette with measures, SQL with views, SQL with functions. Qwen4-35B, then the 4B models | Pipette with measures has at most 0.75 of the real errors of the better SQL side |
| 4 | Proof on new questions, whose writers see neither the measures nor our results | the same mark |
| 5 | Train the 4B model on generated programs over many catalogs; test on a company it has not seen | its own plan |

**What would make us change course:** if SQL with functions does as well in step 3, required settings and measures are still right, but they are not a reason for a language. Then the next candidate is §3 and training (§5), where a closed, checkable form should matter most.

## 7. The whole road, one operator family at a time

This list keeps in view what we want to explore. Only one row is worked on at a time, and each goes through the same loop: write the meaning down, build it, compare it with the best SQL can do, read the errors, then decide what comes next.

| | Family | What it settles that SQL leaves open | What we need to test it |
|---|---|---|---|
| **A** | Measures with required settings, `figures` (§2, §3) | which rows count, which site, which day; how a figure may be combined | have it: the practice company |
| **B** | Periods: `compared to`, complete periods, running totals and rolling windows, filled gaps | the unfinished period, the missing earlier one, days without rows | have most: the weekly and quarterly questions |
| **C** | Retention and cohorts | who is in the starting group, what counts as coming back, customers who never did, cohorts too young to judge | the practice subscription database fits; needs new questions |
| **D** | Funnels and sessions | order of the steps, time allowed between them, one person counted once or each time; when a session ends | event data, which neither practice database has |
| **E** | "Has bought all of", latest per, state on a past date | the empty list, ties, versions | some questions exist; needs more |

- **A comes first** because our errors are there, and because the others are built on it: retention *of what*, a funnel *by which channel*. The required settings of A are also the pattern for C and D: a retention without a stated starting group should be refused just as stock without a site is.
- **C and D are where hand-written SQL is longest.** They are general, not tied to one company, so they belong in the standard library and in every small model's training. Our questions hardly have them, which says something about the questions and not about their worth.
- **The order may change** after each round, by what the errors show. A family leaves the list only with a measured reason.

## 8. Decisions

Agreed on 31 December 2026:

1. Start with measures and required settings. Retention, funnels and sessions stay in the plan and follow, one family at a time (§7).
2. A program without a required setting is refused, with the options.
3. The new source is called `figures` for now.
4. The rival is SQL with functions.
5. The small model is to be trained on programs generated from many catalogs. This gets its own plan.
