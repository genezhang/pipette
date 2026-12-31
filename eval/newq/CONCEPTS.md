# Business concepts as ready-made views: a trial, planned before the run

**Status:** 31 December 2026: written before the run.

**Why.** Intent operators are a design principle of Pipette (`docs/design/pipette.md` §6), and domain operators are not built. Of the 37 real errors left on the 77 newer questions, 22 are about how the company's data works: a fact not known or not used (12), till sales counted twice (6), a sign (4).
An operator would do that work itself. Text did not help Qwen4 clearly (WORDS.md, FACTS.md). Views are a cheap stand-in: they can carry the logic, but not required settings or checks of their own. If they do not help, operators for the same concepts probably will not either.

**The views** (`concepts/views.sql`, text in `concepts/spec.py`): booked sales, invoiced sales, till sales, ledger, stock changes, stock on hand, customer invoices, supplier bills, purchases. They were checked against the definitions page: sales, revenue, net income, balance sheet, stock per product and site, and open amounts are equal to the cent.
Both languages get the same text about them, in a section of its own. (At first Pipette's was one line in a long list, and in a try-out it did not use them. Changed before the run; then it did, on 2 of 5 random questions, SQL on 1 of 7.) It asks the model to use a view when it fits. All base tables stay.

**Not blind.** They were written by the one who read the errors, from the definitions page and the known facts, not for single questions. The questions have been read too. So this is a trial that decides whether to build, and not proof. Proof needs new questions, whose writers do not know the views.

**Run.** 196 practice questions on this database (119 + 77), Qwen4-35B, thinking on, temperature 1.0, top_p 0.95, top_k 20, two runs, first answer and second look, SQL and Pipette. Baselines at the same settings without views: SQL from `SAMPLED.md`; Pipette from the run of the night before (119) and a new one (77).

**Measure** (`concepts_test.py`): real errors after the second look, that is wrong in content or no answer. 392 answers per language and side.

| Word, per language | When |
|---|---|
| worth building | real errors at most 0.75 of the baseline, and p < 0.05 (sign test by question, both runs added up) |
| unclear | fewer than the baseline, but not that |
| no gain | as many or more |

The word for Pipette decides, since that is where operators would be built. If SQL gains as much, the gain comes from the encapsulation and not from the language, and we say so.

**Also reported:** first answers; labels; how many answers use a view, and the error rate with and without; the questions that got worse; the 77 and the 119 apart; tokens.
