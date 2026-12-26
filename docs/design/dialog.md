# Dialogs: a question built from simple steps

Status: proposal, 26 December 2026. A test plan; nothing here is built.

People do not ask for a complicated result in one breath. They ask something simple, look at the answer, and add the next piece. Our
tests so far give the model the finished question: about 90 words, with every condition at once. This note plans a test in which
the question grows step by step, and names what Pipette may need for it.

## 1. What is new in a dialog

```
1  Sales by product category in 2013.
2  Only the resellers.
3  Compare with 2012.
4  Just the ones that went down.
5  Sorry, I meant orders by ship date. Same thing again.
```

Each step is easy. The mistakes are in between:

| Between steps | Mistake | Example |
|---|---|---|
| **A condition must carry over** | it is dropped | step 3 compares all channels again |
| **A condition must end** | it is kept | "And for the whole company?" still counts resellers only |
| **"Those" means the rows just seen** | they are chosen anew | "the same five products last year" becomes last year's top five |
| **An earlier step changes** | later steps keep the old one | step 5 changes the date in one place out of two |
| **The grain changes** | the old grain stays inside | from products to categories by averaging the averages |

None of them gives an error message. A dropped condition is the kind of silent error this language exists for.

A worked example from TPC-D: "the minimum cost of brass parts of size 15 from suppliers in Europe", then "the suppliers in Europe who
supply at that cost". If the second step leaves out "in Europe", it can list a supplier elsewhere with the same price.

## 2. What others have

| Source | What it is | Use for us |
|---|---|---|
| **SParC** (2019) | about 4,300 sequences of questions, CC BY-SA 4.0. The two models tested in the paper fell from 31 and 39% right on the first question to 1 to 2% from the fourth on | the kinds of steps people take. Small databases, and surely in every model's training |
| **CoSQL** (2019) | about 3,000 dialogues, CC BY-SA 4.0 | as above |
| **MTSQL-R1** (2025) | training for long dialogues. Its judge has a class for our first two rows: "under-carry" and "over-carry" | the names, so that results can be compared |
| **BIRD-Interact** (ICLR 2026) | 600 tasks with a simulated user | **not used.** It is built on LiveSQLBench's tasks, and half of LiveSQLBench is kept closed for our final check |
| **DySQL-Bench** (2025) | 1,072 tasks with a simulated user, on BIRD and Spider 2 databases | later, perhaps |
| **TPC-DS** | 99 query templates: three sales channels, returns, stock, dimensions with history | practice, taken apart into steps. Its text stays on our machines: the licence does not cover passing it on. No timings and no benchmark results |

The idea is much older than language models: an incremental session in which each query uses the results before it, with sequence, branch and
repetition, and with going back to an earlier step.

What we have not found is a measurement of *where* in a dialog silent errors begin, or whether a pipeline language helps there.

## 3. The questions this test answers

1. Is the final answer less often silently wrong when the question comes in steps than when it comes all at once?
2. At which step does the first error happen, and is it a carry-over mistake or an ordinary one?
3. Is that different in Pipette and in SQL? A step often adds a stage at the end of a pipeline, where SQL has to be rebuilt. That is our guess, and it can be wrong.

## 4. The pilot

**30 dialogs from the practice questions.** Those 158 are open, have checked answers, and we have saved runs of the finished questions in both
languages. We take questions with at least three conditions, at random.

- **Taking apart.** A session that does not know our rules splits a question into 3 to 5 steps as a person would say them. All steps together state
  what the finished question states, no more and no less. A second session checks that.
- **Turns that a finished question does not have.** In 10 of the 30, one step ends a condition; in another 10, a late step changes an
  earlier one. Their final answers differ from the finished question's, so they count for question 2 only. That leaves 10 plain ones, too few for
  question 1, so those two kinds also have a plain version without the extra step.
- **Every step has its own reference answer,** written twice and compared, as before. It states the full meaning so far: "resellers, 2013, by category".
- **Form.** Steps are short. Names, rounding and ties come from the catalog's `says` lines (`default_settings.md`). Steps before the last may show extra
  columns; the last one states its columns.

**Running it.** The model sees the earlier questions, its own queries and the first rows of their answers. It goes on from its own answer even if
that was wrong, as in real life.

| Version | Language | How it is asked |
|---|---|---|
| L-S | SQL | all at once (saved) |
| D-S | SQL | in steps |
| L-P | Pipette | all at once (saved) |
| D-P | Pipette | in steps |

Two runs each with Qwen4-35B, about 240 answers per language: roughly 2.5 hours for SQL and 9 for Pipette.

**What we count**

- the final answer: right, silently wrong, failed;
- the first wrong step of each dialog, and its kind from the table in §1. Two sessions sort them without knowing the language's results;
- steps that are wrong only because an earlier one was. They are not counted as new errors.

**What 30 dialogs can show.** The kinds of mistakes, and very large differences. Not whether Pipette is better than SQL. If the pilot says a larger test is worth it, that one gets
new dialogs, kept closed, and its size is worked out from the pilot's numbers.

## 5. What Pipette may need

In this order, and only if the pilot shows the mistake it is for.

1. **A change note.** Both programs are at hand, so the runner can compare them: `Since the last step: added channel = 'reseller'; no longer there:
   year = 2013`. It works for SQL as well, needs no model, and can be tried on the pilot's saved answers. **We build it if carry-over
   mistakes are at least a third of the first errors.** It is a note and never a refusal, since dropping a condition is often what was asked.
2. **Reading the program back.** One sentence saying what was computed: "Reseller sales before tax by category, 2013 against 2012, by order date." It has to be
   made from the program and not by the model, because a model describes what it meant to write. A person who sees "by order date" can object.
3. **`save`** (`fork_and_save.md` §4) lets a step start from an earlier result. A dialog shows a gap in that design: `refresh paid` runs one saved result again,
   but not those built on it. Changing an early step needs both a new definition for a saved name and a re-run of everything after it.

**Asking back** when a step is unclear ("last year: calendar or fiscal?") is a different test, because someone has to answer. It comes after this one.

## 6. Decisions

1. **Start from the practice questions, with 30 dialogs?** Proposed: yes. No new closed questions are used up.
2. **Add practice dialogs from TPC-DS?** Proposed: after the pilot, about 15, kept on our machines.
3. **Would the user write a few?** Taking two or three of the 20 opened questions and writing down how one would really arrive at them would show whether the
   sessions' way of taking questions apart is realistic. It is the only human evidence we can get.
4. **Pipette and SQL both, although Pipette takes most of the time?** Proposed: yes. If time is short, SQL first: it already answers questions 1 and 2.

## Sources

[SParC](https://arxiv.org/abs/1906.02285) · [CoSQL](https://arxiv.org/abs/1909.05378) · [MTSQL-R1](https://arxiv.org/abs/2510.12831) ·
[BIRD-Interact](https://arxiv.org/abs/2510.05318) · [DySQL-Bench](https://arxiv.org/abs/2510.26495) · [TPC-DS](https://www.tpc.org/tpcds/)
