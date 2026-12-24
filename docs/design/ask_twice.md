# Asking twice

Status: proposal, for review (23 December 2026). Follows `catalog_definitions.md`.

## 1. Why

Rules catch mistakes that can be seen in a query: amounts repeated by a join, a day cut short, a null that
changes a count. With thinking on and a page of definitions, most of what Qwen4-35B still gets wrong is not of
that kind. It leaves out a condition the question states, takes the wrong sign, or starts a moving average
without its earlier rows. The query is valid and answers another question, so no rule can see it.

Such mistakes are often careless rather than consistent: asked again, the model does not make the same one.
So a second, independent answer can expose them. When the two answers differ, at least one is wrong, and the
answer is held back instead of shown.

What the records we already have say. None of this needed new model calls, and none of it was planned before
the results were known (§5 says how it will be tested properly).

**Same model, same language, asked twice** (the facts pilot: 59 main questions, with definitions; two runs,
each used once as the answer and once as the check):

| | Silently wrong | Silently wrong among answers shown | Right answers held back |
|---|---|---|---|
| Qwen4-35B, thinking on | 26% → **10%** of questions | 13% | 1 in 10 |
| Qwen4-35B, thinking off | 64% → 27% | 49% | 1 in 5 |
| Sonnet 5.6 | 4% → 2% | 2% | 1 in 38 |
| Sonnet 5.6, tables and columns only | 33% → 31% | 32% | 1 in 80 |

**Same model, Pipette and SQL** (earlier evaluation runs of Qwen4-35B; the answer shown only when the two
languages agree):

| Set | Arms | Silently wrong | Right answers held back |
|---|---|---|---|
| BIRD dev, 977 | untrained, both languages | Pipette 30.5% or SQL 30.2% → 13.3% | Pipette's 18%, SQL's 24% |
| BIRD dev, 977 | trained, both languages | Pipette 31.8% or SQL 27.4% → 14.4% | 15%, 22% |
| LiveSQLBench dev, 208 | trained, both languages | Pipette 50.0% or SQL 71.2% → about 9% | 38%, 32% |
| Clean suite, 122 | trained, both languages | 10.7% or 1.6% → 0% | 8%, 18% |

BIRD's own answers are often wrong themselves (63 of 495 in an audited subset), so part of what remains there
may be right.

What this shows:

- **It halves the silent errors, or better, for a model that errs carelessly,** and costs one right answer in
  five to ten. For Qwen4 with thinking on, that is the only measure we have that reaches the remaining errors.
- **It does nothing for errors a model makes every time.** Without definitions, Sonnet gives the same wrong
  answer twice. Asking twice adds to definitions and rules, and replaces neither.
- **Two languages halve them too,** on sets the pilot did not touch, but hold back more right answers (15–24% on
  BIRD) than one language twice did in the pilot, since the model is weaker in one of the two. We have no
  same-language pair on BIRD to compare directly; §5 measures one.

## 2. What a person sees

- **The two agree:** the answer, as today. Nothing says it was asked twice, unless the person asks.
- **They differ:** no answer is shown as *the* answer. Instead: "Two attempts gave different answers", the two
  answers side by side, what each did differently in plain words (the conditions, the grouping, the sign), and
  an offer to ask a third time or to pick one. Often the difference is a reading of the question, and then it
  is a question back to the person: "did you mean orders that were confirmed, or all of them?" This is the same
  as `readings` (`fork_and_save.md`), arrived at from the other side.
- **One of the two fails** (refused, or a check failed): the other is shown, with a note that only one attempt
  ran to an answer. Whether that is safe enough is measured too (§5).

## 3. What counts as the same answer

The same rows, in any order unless the question asks for one; columns matched by position, or in another order
when their values match; numbers equal to six significant digits; text without regard to case or surrounding
spaces; a date and its midnight the same. Two answers that differ only in a label ("Goods / Hydration" and
"Hydration") count as different, since one of them is wrong. Above 10,000 rows, the counts and a checksum of
the rows are compared.

This is the pilot's comparison of answers (`eval/pilot/score.py`), which the numbers above used.

## 4. Where it lives

Pipette does not call models, so asking twice belongs to whatever does: the evaluation harness, an agent, or
the MCP tool when it exists. Pipette gives it two pieces:

1. `pipette agree a.json b.json`: two `run` outputs in, `same` or `different` out, with the rows found in only
   one of them, and (for Pipette programs) which stages differ. A library function does the same.
2. An arm in the evaluation harness that asks twice and reports the four numbers of §1.

The two attempts can run at the same time, so the wait stays one answer's. The model work doubles.

## 5. How we will know it works

Measured before any of §4 beyond the harness arm is built, with the thresholds written here first.

- **A1, no model calls:** what §1 did, on the cross-language pairs, written up with the numbers above.
- **A2, Qwen4-35B, thinking on, twice, on questions not used to choose this:** LiveSQLBench dev (208) and
  BIRD dev (977), Pipette with the catalog text of `catalog_definitions.md` where it exists, else as today.
  About 3 to 5 hours on bronco.
- **Worth building** if, on each set, silent errors among the answers shown fall to at most 60% of what they
  are when one answer is shown, while at most 15% of right answers are held back.
- Also reported, not thresholds: a third attempt, with two of three agreeing as the rule; how often only one
  attempt ran to an answer and that one was wrong; Sonnet on the same questions, to see how much is left
  for a strong model.

## 6. Decisions to make

1. **Measure A2 now, on bronco?** Pick: yes. It needs no code beyond the harness arm.
2. **When the two differ, show both or neither?** Pick: both, side by side, and never as one answer.
3. **Thresholds as in §5?** Pick: yes.
