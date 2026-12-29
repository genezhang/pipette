# Dialogs: a question built from simple steps

Status: approved 26 December 2026 (§6), changed on 27 December with the user's agreement, after they had written three dialogs (§4, "What a person did"). The pilot has run in SQL, also with a second look after
every step (results in §4), not yet in Pipette. Nothing here is built.

People do not ask for a complicated result in one breath. They ask something simple, look at the answer, and add the next piece. Our
tests so far give the model the finished question: about 90 words, with every condition at once. This note plans a test in which
the question grows step by step, and names what Pipette may need for it.

The idea is not new. Zhang (1998) lets a user reach a complex query through a series of simple ones, where a session has sequence, branches and repetition, and a step can be changed and the later
ones run again.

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
| **Parts are put together** | rows are lost, or the wrong earlier result is used | West and East are matched, and what only one of them sold is gone |

None of them has to give an error message. A dropped condition is the kind of silent error this language exists for.

An example: "the lowest price of each part from suppliers in Europe", then "the suppliers who charge it". If the second query leaves out "in Europe", it
can list a supplier elsewhere with the same price.

## 2. What others have

| Source | What it is | Use for us |
|---|---|---|
| **SParC** (2019) | about 4,300 sequences of questions, CC BY-SA 4.0. The two models tested in the paper fell from 31 and 39% right on the first question to 1 to 2% from the fourth on | the kinds of steps people take. Small databases, and public since 2019, so models have probably seen it |
| **CoSQL** (2019) | about 3,000 dialogues, CC BY-SA 4.0 | as above |
| **MTSQL-R1** (2025) | training for long dialogues. Its judge has one class for our first three rows, with "under-carry" and "over-carry" as cases | the names, so that results can be compared |
| **BIRD-Interact** (ICLR 2026) | 600 tasks with a simulated user | **not used.** It is built on LiveSQLBench's tasks, and half of LiveSQLBench is kept closed for our final check |
| **DySQL-Bench** (2025) | 1,072 tasks with a simulated user, on BIRD and Spider 2 databases | later, perhaps |
| **TPC-DS** | 99 query templates: three sales channels, returns, stock, dimensions with history | practice, taken apart into steps. We keep its text on our machines, since the licence attaches conditions to passing it on. No timings and no benchmark results |

`fork_and_save.md` §5 already plans tasks of 3 to 5 programs to measure saved results. The dialogs here can serve for that too.

SParC gives accuracy by turn. What we have not found is how many of the errors are silent, of which kind they are, or whether a pipeline language helps.

## 3. The questions this test answers

1. Is the final answer less often silently wrong when the question comes in steps than when it comes all at once?
2. At which steps do mistakes arise, and are they carry-over mistakes or ordinary ones?
3. Is that different in Pipette and in SQL? A step often adds a stage at the end of a pipeline, where SQL has to be rebuilt. That is our guess, and it can be wrong.
   It does not hold for a dialog from parts, where SQL only needs one more `WITH` query.

## 4. The pilot

**40 dialogs from the practice questions.** Those 158 are open and have checked answers. They are drawn at random, and so is the kind each
is to become. If one does not split naturally in that kind, or needs fewer than three steps, it is skipped with a reason and the next one is taken. The three questions the user took apart are
left out of the draw.

| Kind | Number | Counts for |
|---|---|---|
| Plain, by adding: each step adds a condition or a column to the one before | 20 | all three questions |
| Plain, from parts: some steps work out separate results, a later step puts them together | 10 | all three questions |
| One step ends a condition | 5 | questions 2 and 3 |
| A late step changes an earlier one | 5 | questions 2 and 3 |

- **Taking apart.** A session that does not know our rules splits a question into 3 to 5 steps as a person would say them. In a plain dialog all steps together state
  what the finished question states, no more and no less. It also marks which kinds of §1 each step gives a chance for. The last step also states the form of the answer (columns, rounding, ties), as the finished question
  does. A second session checks both.
- **Every step has its own reference answer** and one correct query in each language. The answer is written twice and compared, as before. It is for the full meaning so far:
  "resellers, 2013, by category". For a step that works out a part, that is this part alone: "do the same for the East" means the East, not both.

**What a person did.** The user took three practice questions apart by hand, knowing the finished question:

- **Two of the three were built from parts.** In short: orders per product in the West in April and May 2025, the same for 2026, the differences, the same for the East, match West
  and East. The third adds to the step before, as our own example in §1 does. Hence the 10 dialogs from parts. The number is a choice; three dialogs cannot give it.
- **Conditions were left out.** One dialog does not name the sales channel, another does not say "confirmed orders only". Taken literally, the one without the channel lists 32 customers
  instead of 8.
- **A join can lose rows between the steps.** Three of 13 products had orders in only one of the two periods in one of the channels. The question counts them as zero, and a plain
  join of the two periods drops them without a word.

With these details filled in, all three reach the reference answer.

Three sessions that had not seen these dialogs then took the same questions apart. **None of them worked from parts;** they changed one table step by step. So the instructions for the
40 ask for the kind by name. Which way is more common among people we cannot tell from one person, who knows databases well.

**The three dialogs also run as they were written,** beside the 40 and outside every count, to see what a model does with a condition nobody stated: does it say what it assumed?
They run from their own history only, since a condition nobody stated has no agreed correct history. They are too few for a number.

**Two ways to run the steps**

- **From its own history.** The model sees the earlier questions, its own queries and the first rows of their answers, and goes on from there even if they were wrong, as in
  real life. After a failed step it sees that there was no answer.
- **From a correct history.** Each step is asked once with correct earlier queries. A mistake here belongs to this step, so mistakes can be counted by step without an
  earlier one hiding or causing them.

| Version | Asked | Used for |
|---|---|---|
| All at once | the 30 finished questions | question 1 |
| Steps, own history | 40 dialogs | question 1 |
| Steps, correct history | 40 dialogs | question 2, and question 3 beside the own history |

Each in SQL and in Pipette, with Qwen4-35B, one run each. **Everything is run anew** with one compiler and one catalog; the saved runs had others. **SQL gets our
checks too,** so question 3 compares the languages and not "with checks" against "without". The compiler and catalog are fixed before the SQL run and stay the same for
Pipette's, even if that runs later.

**A correct history helps Pipette more.** The correct earlier queries are also examples of a language the model does not know. So question 3 is reported from both histories, with
the first step, which has none, apart.

**Cost.** At 4 steps a dialog, 350 answers per language, and 15 for the user's three dialogs. Two at a time that is 2 to 4 hours for SQL and 7 to 16 for Pipette, depending on what else the machine does.

**What we count**

- **The final answer:** right, silently wrong or failed, own history against all at once, on the 30 plain dialogs.
- **Each step from a correct history:** right, silently wrong or failed. Two sessions sort the wrong ones into the kinds of §1 or "ordinary mistake". They see the queries,
  so they know the language, but not our expectation or any totals. Mistakes are given per chance: a condition that must end comes up about five times in each language.
  Rows lost when parts are put together are counted by themselves as well.
- **An answer is right** if it has the reference's rows and columns. Steps before the last do not state their form, so there more columns, another rounding, another name for the same
  thing, empty for 0 and rows tied at a cut are not counted as wrong, but listed apart.

**What this can show:** which of the common kinds of mistakes occur and roughly how often, and very large differences. With 30 pairs, all at once and in steps would have to differ on about 8 to 1 questions, and two runs of the
same setup already differed on about 15% of the practice questions in SQL and 22% in Pipette. It cannot show whether steps or Pipette are better. If the numbers call for a larger test, it gets
new dialogs, kept closed, and its size is worked out from these. The dialogs from parts are also reported apart, but 10 pairs show nothing by themselves: even 5 to 0 could be chance (p = 0.06).

### Result in SQL, 27 December 2026

Qwen4-35B with thinking on, 333 answers, one run, no faults. The steps of the user's 15 have no reference answers, so they were read by hand. Of the other 318, 245 match the reference, 23 the scorer accepted as another form of it, and 50 it called silently wrong.
Two readers sorted those 50 by cause, separately, and agreed on 49.

**What counts as wrong here.** The readers found 17 of the 50 right in content: an extra column, another name, buckets as rows, a cent of rounding. In 3 the step's words allow the answer. We count these as right, also in last steps, which is
milder than the rule above. A review then found two all-at-once answers that had passed as another form and are wrong: one lists 2,131 rows instead of 21, one has a wrong product at the cut. They count as wrong.

| Wrong in content | First step | Later steps |
|---|---|---|
| From a correct history | 5 of 40 | **0 of 104** (94 match, 10 accepted on content) |
| From its own history | 5 of 40 | 16 of 104 |

- **No condition from an earlier step was dropped, kept too long or taken from the wrong step.** All mistakes are ordinary ones: a sum instead of a count, a unit looked up under the wrong name, a condition of that very step left out
  ("goods", "the distribution center"). From a correct history, mistakes per chance:

  | Carry over | The rows just seen | Another grain | A condition ends | An earlier step changes |
  |---|---|---|---|---|
  | 0 of 101 | 0 of 33 | 0 of 10 | 0 of 5 | 0 of 5 |

  So this says something about carrying over, and almost nothing about ending or changing a condition: 0 of 5 fits a true rate of up to 45%.
- **An early mistake stays.** The 21 wrong answers from its own history lie in 7 dialogs, and 5 of these ended with a wrong answer. Of the 16 in later steps, 13 had the mistake in the query before and 3 were new.
- **In steps or all at once: no difference shown.** On the 30 plain dialogs the final answer was wrong 2 times in steps and 6 times all at once (5 questions against 1, p = 0.22). Held strictly to the reference it is 6 against 9.
  A step took 26 seconds and an all-at-once question 41, but a dialog has three to five steps.
- **Lost rows, counted again** with left joins and conditions over several tables: the warning would come up for 22 answers, 20 of them right in content, and none is wrong for this reason. It stays unbuilt.

**The user's three dialogs show mistakes the 40 do not.** They are in no count. None reached the intended answer (one did later, with a second look; see below):

- **Two conditions got lost.** Steps 3 and 4 kept only products declining in the West and growing in the East. The step that matches West and East started again from the unfiltered orders and listed 36 products instead of 13. This can be
  read as a dropped condition or as parts put together from the wrong result.
- **The channel nobody named:** the model took all channels. It also misread "total invoiced". Whether it would say what it assumed was not tested after all: the prompt asks for a query only and says that anything else is ignored.
- **Services without a cost came first,** because PostgreSQL sorts NULL first in descending order; Pipette sorts it last. Our check for this did not fire: it does not look at NULLs that come out of a sum.

**How far this goes.** One model, one run, practice questions, and dialogs whose steps state every condition. A correct history also shows the model correct queries on the same tables, so 0 of 104 is a best case. The readers were helper sessions of
the project, asked to judge from the queries and rows alone; they were not as closed off as the sessions that wrote the dialogs.

**What follows**

- **SQL gives no reason to build the change note:** none of its mistakes is of the first four kinds, and the rule asks for at least 8. The rule counts either language, so it stays open until Pipette has run. The user's dialog is a reason to
  test with more dialogs written by people.
- **The first step matters most.** What helps there is what helps a single question: definitions and the second look (`coverage_step.md`). Whether a second look after each step stops an early mistake from spreading was tried next (below).
- **The prompt should let the model say what it assumed,** before a test asks whether it does.

### A second look after every step, SQL, 28 December 2026

**Question.** Does the second look of `coverage_step.md`, after every step instead of once, stop an early mistake from spreading? The rule was fixed before the run: over two runs together at least a third fewer wrong steps; at least 4
dialogs with fewer wrong steps and at most 1 with more; at most 3 right answers turned wrong.

**Setup.** The same 40 dialogs, model, compiler, catalog and database, with the model's own history. The version without a look is the run above and a second one like it. The version with a look starts from the same answers and asks for new
ones only after it has changed a query. Every answer that the scorer did not call right went to two readers, once, shuffled and without its version. They disagreed on whether it is wrong for 6 of 129, and those count as wrong:
whether amounts of two channels may be added up (4 answers of one dialog), and which of two products tied after rounding makes the cut (2 of another). Run 1 has 24 wrong steps here and 21 above: one had passed as another form, and on two the readers now
disagreed where both had accepted them before.

| Over both runs | Without | With a look after every step |
|---|---|---|
| Wrong steps, of 288 | 47 (24 and 23) | 33 (17 and 16) |
| Wrong first steps, of 80 | 12 | 8 |
| Wrong later steps, of 208 | 35 | 25 |
| ... where the step before was wrong too | 29 | 19 |
| ... where it was not | 6 | 6 |
| Wrong final answers, of 80 | 10 | 8 |
| Dialogs with fewer / more wrong steps | | 6 / 2 |

**The rule is not met.** 47 to 33 is 30% fewer, and a third was asked for; 2 dialogs got worse, and 1 was allowed. The third condition holds: the look put 10 answers right and spoiled 1. With either reader's verdicts alone the first condition also
fails, by one answer (47 to 32, 43 to 29); one reader sees only 1 dialog worse, because the other got worse by a single answer they disagree on.

**What it hints at.** In later steps, all of the drop is in mistakes taken over from the step before, which is what the look was meant to do. But it is a hint and no proof: over the 8 dialogs that changed the difference can be chance (sign test
p = 0.29), and no dialog got better in both runs. Steps that kept a saved answer went from 28 wrong to 23 (of 218), newly asked ones from 19 to 10 (of 70); the second pair contains the noise of asking again.

- **What it costs:** about 70 seconds a step on top of 25, and about four times the output.
- **What it spoiled:** "nothing booked counts as zero". The query had every account in every month; the look took that for a mistake and kept only the months with bookings. The two later steps built on it.
- **What it leaves:** 12 of the 33 mistakes, in three dialogs, are only that services are listed where the person said "our goods"; in 2 more that is one of two mistakes. That "goods" is a value of the product's type stands only in the
  description of the column. The look often names the word and takes it for "our products". Once it weighed the filter and decided against it. Where a step says "goods only", the model filters.

  Single questions show the same. The reference queries of 13 of the 158 practice questions filter on the product type. With the column described and thinking on, Qwen4 left the filter out in 8 to 11 of them in each of six saved runs, SQL and Pipette, and 4 to 7 of
  these answers were silently wrong; most of the others were right without it. Sonnet never left it out.
- **The user's three dialogs,** read by hand: one now reaches the intended answer, the one where services without a cost came first. In the other two nothing changed: the two conditions stay lost, and "total invoiced" is still misread.

**What follows**

- **The look stays where it was tested:** once, on a finished question.
- **No check for words like "goods".** We tried the simple form on 1,580 saved SQL answers: speak up when a word of the question is the described name of a column's value and the query does not use that column. It would flag 16% of the right answers
  and 12% of the silently wrong ones, and 34 of the 158 reference queries. Such words often stand in a question without being a condition.
- **What to try instead:** put a word that people use as a condition among the business definitions, where net revenue and operating expense already are, and not only in the description of a column.

## 5. What Pipette may need

In this order, and only if the pilot shows the mistake it is for.

1. **A change note** (the pilot in SQL gives no reason for it; open until Pipette has run). Both programs are at hand, so the runner can compare them: `Since the last step: added channel = 'reseller'; no longer there:
   year = 2013`. It works for SQL as well, needs no model, and can be tried on the pilot's saved answers. **We build it if** the first four kinds of §1 make up at least a third of the
   wrong answers from a correct history, after the first step and in either language, **and** there are at least 8 of them. Mistakes in putting parts
   together are left out of this count, since the note does not help there. In a dialog from parts it compares with the earlier step the program is most like, not always the last. It is a note and never a refusal, since dropping a condition is often what was asked.
2. **Reading the program back.** One sentence saying what was computed: "Reseller sales before tax by category, 2013 against 2012, by order date." It has to be
   made from the program and not by the model, because a model describes what it meant to write. A person who sees "by order date" can object.
3. **`save`** (`fork_and_save.md` §4) lets a step start from an earlier result. A dialog shows a gap in that design: `refresh paid` runs one saved result again,
   but not those built on it. Changing an early step needs both a new definition for a saved name and a re-run of everything after it.

**Tried and not built: a warning about rows lost in a join.** A plain join of two grouped results leaves out what only one of them has, like the three products in §4. We tried such a
warning on the saved practice answers in SQL: 158 questions, 8 runs, two models, 1,071 right and 193 silently wrong.

| The warning comes up when | Right answers | Silently wrong |
|---|---|---|
| both sides are grouped (28 answers have such a join) | 12 | 1, wrong for another reason |
| or a group is lost in a plain join with an ungrouped side | 15 | 3 |

One of the three is wrong for exactly this reason, but through a left join, which this trial did not look at; the warning came up for other joins in that query. A wider trial by the
reviewer that includes left joins came up for 86 right answers and 12 silently wrong ones. We found one clear case of the mistake among the 193. In a dialog the models join
earlier results more often, so we counted again on the pilot's answers in SQL, with left joins and conditions over several tables (§4): no case of this mistake, 20 right answers flagged.

**Asking back** when a step is unclear ("last year: calendar or fiscal?") is a different test, because someone has to answer. It comes after this one.

## 6. Decisions

The user agreed to all four on 26 December 2026, and wrote three dialogs on 27 December. They are written from three practice questions, so that they could be compared with the
sessions' versions of the same questions.

1. **Start from the practice questions, with 40 dialogs?** Proposed: yes. No new closed questions are used up.
2. **Add practice dialogs from TPC-DS?** Proposed: after the pilot, about 15, kept on our machines.
3. **Would the user write a few?** 20 of the new questions have been taken out of the closed set for a person to read. Taking two or three of them and writing down how one would
   really arrive there would show whether the sessions take questions apart in a realistic way. It is the only human evidence we can get.
4. **Pipette and SQL both, although Pipette takes most of the time?** Proposed: yes, SQL first. It already shows which mistakes occur, and Pipette's run can wait
   for a free machine.

## Sources

G. Zhang, *Interactive Query Formulation Techniques for Databases*, PhD dissertation, University of California, Los Angeles, 1998.

[SParC](https://arxiv.org/abs/1906.02285) · [CoSQL](https://arxiv.org/abs/1909.05378) · [MTSQL-R1](https://arxiv.org/abs/2510.12831) ·
[BIRD-Interact](https://arxiv.org/abs/2510.05318) · [DySQL-Bench](https://arxiv.org/abs/2510.26495) · [TPC-DS](https://www.tpc.org/tpcds/)
