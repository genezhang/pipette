# New test questions

**Status:** agreed, 25 December 2026. Decisions in §9.

## 1. Why

Since the pilot we have changed Pipette's checks, its texts and our ideas about what goes wrong, all by reading the same 158 questions. A gain
measured on them may only mean that we learned those questions. From now on **the 158 are the practice set**: anything may be tried on them, and no
claim rests on them. Claims need questions nobody has worked on, and a database we have not tuned to.

Three things from the pilot shape this plan:

- **The gains we expect are small.** The note on empty-looking answers reaches 11 of the pilot's 193 silent errors. Conditions left out, which a "did I cover every
  condition?" step is aimed at, are about 17 of Qwen4's 84 (one reader's count). If about half of what they reach is mended, that is some 4% of all answers. This is a guess
  until the step has been tried.
- **Two runs of the same setup already differ.** Qwen4 is silently wrong in one run and not in the other on 23 or 24 of 158 questions in SQL, and on 35 in Pipette. This noise is larger than the
  gain.
- **About 25 of Qwen4's 84 silent errors are right numbers in another form:** "Goods / Hydration" for "Hydration", empty for 0, a cent off. The questions did not say
  which form they wanted.

## 2. What it should settle

| | Claim | Compared | Can 300 questions show it? |
|---|---|---|---|
| **C1, main** | The checks and the coverage step lower the share of silently wrong answers | SQL without them, with the checks, and with both, all from the same first answer | yes, from about 4% of answers mended |
| C2 | Written definitions help on a new database | SQL with the schema alone, and with definitions | yes, if the effect is near the pilot's |
| C3 | Pipette is silently wrong less often than SQL | both with definitions and with their checks | only a difference of about 10 points |

**Only C1 decides anything,** and in it the comparison of both steps with neither. The checks alone are shown beside it, to see which step did the work. C2 and C3 are reported with their intervals. This
replaces the main comparison of `column_facts.md` §4 (P2 against P1, 50 fresh traps in each area), which belonged to rules we have not built.

The model is Qwen4-35B, untrained, thinking on. Sonnet answers once for reference: it was silently wrong on about 5% in the pilot, too few to show a drop.

## 3. How many questions

**300.** Chance of a significant result (two-sided sign test at 5%, computed exactly for one answer per question):

| C1: answers mended / broken | 200 questions | **300** | 400 |
|---|---|---|---|
| 9% / 1% | 0.96 | **1.00** | 1.00 |
| 6% / 1% | 0.73 | **0.91** | 0.97 |
| 4% / 0.5% | 0.56 | **0.81** | 0.92 |
| 4% / 1% | 0.36 | **0.58** | 0.73 |
| 4% / 2% | 0.13 | **0.22** | 0.30 |

| C3: difference in points | 200 | **300** | 400 |
|---|---|---|---|
| 5 | 0.21 | **0.31** | 0.40 |
| 8 | 0.45 | **0.63** | 0.76 |
| 10 | 0.62 | **0.80** | 0.91 |

- **The same first answer** is what makes C1 affordable. Checks and the coverage step act after the model has written a query, so all three arms start from one saved first
- **What "the first answer" is:** the last query of the saved run, the one that ran. A query the database itself refused was already repaired in that run, without our steps, so all arms share that repair. A saved run that ended without an answer stays failed in every arm.
  answer and differ only from there on. In separate runs, noise would hide a gain of this size. The harness needs a small addition to continue from saved answers.
- **C1 depends on breaking almost nothing.** Hence the gate in §6.
- **C3 cannot share an answer.** In the pilot, 12 to 13% of the questions were silently wrong only in Pipette or only in SQL, each way, and the second table assumes that.
- Two runs per question add some power, which the tables leave out.
- For the note on empty-looking answers alone no affordable set is enough. We report how often it appears, and how often the model then mends its query.

## 4. The database: AdventureWorksDW

Microsoft's sample warehouse of a bicycle maker. The script and all data are in
[microsoft/sql-server-samples](https://github.com/microsoft/sql-server-samples/tree/master/samples/databases/adventure-works/data-warehouse-install-script) under the MIT licence.
We checked the files on 25 December 2026:

| What it has | Why it matters |
|---|---|
| 28 data tables, about 121,000 sales lines from December 2010 to January 2014, resellers and web apart | business analytics, which the pilot had little of |
| A general ledger of 39,409 rows: 34,563 actual and 4,846 **budget** over 37 months; 14 organisations, some partly owned. The budget covers the first 12 months and 6 of the 9 organisations with actuals | budget counted as actual is the warehouse form of "drafts counted" |
| 776,286 rows of daily **stock balances** | adding balances up over time hardly occurred in the pilot |
| 606 product rows for 504 products. 77 have **several versions**, each with at least one price change, and 29% of sales lines are on an old version | history tables, also untested so far |
| Order, due and ship dates; six or more currencies with daily rates; sales targets by quarter | several dates per row, conversion |

**Neither the schema nor the data is ours,** so neither can be shaped to our rules. That is better than the pilot, where the data was.

What we have to handle:

- **Microsoft moved the dates forward by uneven steps, and three columns no longer fit.** The loader repairs them. These are the only changes to business data, the description states them, and each was tested on the
  files:

  | Problem | Repair | Result |
  |---|---|---|
  | All 200 closed product versions end before they start, and half the sales lines are dated before the version they point to | start dates 185 days earlier; a closed version ends on the day before the next price change (28 December 2011 or 27 December 2012) | all 121,253 sales lines fall inside their version, without gaps or overlaps. With 184 or 186 days they do not |
  | Monthly ledger dates such as 1 March and 31 March, and none in February | each date becomes the end of the month of the day before it | 37 months in a row, the budget in the first 12 |
  | Sales targets of 1 July 2011 labelled third quarter, and none for the second | the same rule for the quarter | 12 quarters in a row |

- **Stock is kept per product version,** closed ones included. On the last day all rows add up to 258,981 units and the latest versions alone to 233,377. The description says so, and a question must make clear
  which is meant.
- **Meanings nobody documents,** such as the currency of a sales amount. The definitions page says which reading we use only where the files support it. Questions that hang on anything else
  are dropped.
- **Models know this database.** Its schema is all over the web. For C1 this does not matter, since all arms share their first answer. It flatters
  the absolute scores, makes C2 look smaller (the schema alone tells the model more than usual) and favours SQL in C3 (it has seen SQL for this database and never Pipette). We say so beside them.
- **One database.** A gain here is a gain on one warehouse. §8 has the wider check.
- The script declares 44 foreign keys, and we keep them. Warehouses with undeclared or repeated keys stay untested.

It is loaded into PostgreSQL 17 by a script of ours. The CSV files stay outside the repository.

**Considered and not picked.** *A new Odoo company:* same schema and definitions as the pilot, and our own data again. *AdventureWorks, the transactional one:* no balances and no budget. *BEAVER* (MIT):
real, anonymised data, but on a university's rooms and courses and on cloud networks, with no money or stock. *BIRD:* its questions are in every model's training, and a tenth or more of its answers are wrong.

## 5. The questions

**Where they come from.** As far as they go, from questions real users asked, adapted to our database. None drawn for the pilot is used again, nor its near-twins: a question sharing 60% of its words
with a pilot question or with one already in the pool is removed first.

| Area | Source | Unused, without near-twins | Aim for |
|---|---|---|---|
| Sales, products, customers | Spider 2.0-lite on sales, EntSQL Management | 58 + 66 | 90 |
| Ledger and budget | EntSQL Finance | 276 | 100 |
| Staff and sales targets | EntSQL Human Resources | 104 | 40 |
| Stock and balances | **written for this set** | none | 70 |

- **How many survive is not known.** The pilot kept 158 of 217, but these pools fit less well: many finance questions are about eliminations between companies, and many on staff about ratings and leave, which this
  database does not have. Questions are taken in random order, and a writer skips one, with a reason, if its intent cannot be kept.
- **A first batch of 40,** ten from each area, shows the real rate and cost. The aims above are then fixed, before any more are written.
- **Stock questions have to be written.** The pilot used up the public ones, and EntSQL's Treasury questions are about bank accounts and bills. A writer who knows only the description
  writes them. Results are also given without them.

EntSQL is CC BY 4.0 and Spider 2.0 is MIT, so the adapted questions can be published with their source ids, once they have been used.

**Who does what.** Each role is a separate session. None sees our rules, checks, results or the pilot's questions. **They are started without this project's instructions and stored notes,** which hold
the pilot's results and are otherwise shown to every session.

1. **Describe.** One session writes the description, another the definitions page, before any question exists.
2. **Adapt.** Writers see a source question and the description. Wording and intent stay; names and dates become this company's.
3. **Check.** Someone else decides whether the question has one right answer, and marks it as a trap if a likely wrong query gives another result.
4. **Answer twice.** Two sessions write the reference separately. Where they differ, the question is settled from its own words and the data, or dropped, before any model runs.

**Every question states its form:** which name to show, 0 or empty where there is nothing, how to round, and what to do with ties. The form is stated as an office user would. No
reference has more than 50 rows, the most the harness keeps.

**What we do not do:** pick questions because a rule of ours would catch them, or add some to bring in a mistake. How many traps of each kind came up is reported. If one kind makes up more than 15%
of the set, C1 is also given without it.

**A person's look.** All roles above are sessions of one model family and may share blind spots. If the user reads 20 random questions with their answers, that is the only outside check we have. These
20 are written on top of the 300, since they then count as opened.

## 6. Kept closed

- The questions and answers lie outside every repository, and only their hash is committed, before any model runs.
- Whoever works on the language or the checks does not read them, nor the models' answers to them. The scorer prints counts only.
- **Everything is frozen first,** by commit: compiler, prompts, coverage step, definitions, scorer, temperature 0, turns, token limits and the date the model is told. The coverage step is tuned on the practice set alone.
- **A gate.** On the practice set, checks and coverage step together must mend at least 5% of the answers and break at most 1%. That is more than C1 needs, because a step looks better on the questions it was tuned
  on. If they fail, none of C1 to C3 is run, and the set stays closed for the next idea.
- **It is used once.** After the results are written down it may be read, and from then on it is practice material too.

## 7. Scoring

- *Right*, *silently wrong* or *failed*, with the pilot's lenient comparison and two more rules: empty equals 0, and an amount may be off by one cent. Each reference marks which columns are amounts of money, so that
  the cent does not apply to rates, shares or unit costs. **An answer that needs these two rules counts as right,** and their number is given.
- **C1.** Each question has two first answers, one per run. Per question we count the silently wrong answers over both runs, with both steps and with neither, and take a sign test over the questions that
  differ. **It holds if** p < 0.05 for fewer silent errors, **and** the right answers over both runs are not fewer. A step that turns silent errors into failures passes, so failures are
  shown beside it.
- **C1 is also given without questions where the arms differ only in a label.** Stating the form adds a condition the coverage step can tick off, and mending labels is not what it is for.
- Reported beside it: right, silent and failed for every arm and area; every right answer that a step broke; repairs and tokens; how many traps of each kind came up.
- **Wrong references.** After the run, every question with a wrong answer in any C1 arm goes to two fresh sessions. They see the question, the description and the database, and neither the reference nor the
  answers. A reference changes only if both reach the same other result, and then for all arms. **C1 is judged on the audited references,** and the result before the audit is given
  beside it. In `ask_twice.md` this rule mattered: a quarter or more of the questions it looked at changed.
  *Fixed on 26 December 2026, before any result was seen (`eval/newq/audit.py`, `audit.sh`):* the sessions are Sonnet's, about 25 questions each, with the brief the first answers were made
  with. They also get the definitions page, which every version in the test had. "The same" is the scorer's own comparison. If either session gives the reference's result, or the two differ,
  or one has no answer, the reference stays. The sessions are of the same model that wrote the references, so a mistake that model always makes is not found.

## 8. Later: the wider check

LiveSQLBench's test half has 203 query questions on 11 databases, written by others and held back since we split the set. It stays closed. It is the right check for a finished version, just before a claim in a paper, and it can
be used only once. BEAVER, whose site now announces 8,000 queries, is another candidate; we have not looked at that version.

## 9. Decisions

**Decided 25 December 2026:** 1 to 5 as picked. 6 is still open.

1. **AdventureWorksDW as the new database,** with its dates repaired? *Pick: yes.*
2. **300 questions?** 200 cost a third less, but would miss the gain we hope for nearly half the time, against one time in five. *Pick: 300,* confirmed after the first batch of 40.
3. **C1 as the only claim that decides?** *Pick: yes.* Pipette against SQL needs a larger difference than we now expect to see.
4. **About 70 stock questions written by a model,** and not taken from real users? *Pick: yes,* reported apart.
5. **Keep LiveSQLBench's test half closed for now?** *Pick: yes.*
6. **Will the user read 20 questions?** Optional.

**Added while loading, 25 December 2026:** a fourth repair. From January 2011 on, the calendar table names fiscal years after the year they start in, before that after the year they end in, so "fiscal
year 2010" had 18 months. One year is added from January 2011 on. All other checks of dates and amounts passed, among them two that did not go into the repairs: promotions begin on the same two days as the
price changes, and every sale lies within its promotion.

**Definitions page, 25 December 2026.** Where the data allows two readings, the page picks one and marks it as the company's rule. The largest: ledger amounts are in the currency of their organisation (`dim_organization` names one)
and are reported in US dollars. No model can know this from the schema alone, so C2 is also given without the ledger questions.

**First batch, 25 December 2026.** Counts only; nobody working on the language has read the questions.

| Area | Written or adapted | Skipped by the writer | Checked: clear / reworded / dropped | Both answers agree | Traps |
|---|---|---|---|---|---|
| Sales, products, customers | 10 | 0 | 5 / 5 / 0 | 10 | 10 |
| Ledger and budget | 10 | 2 | 7 / 3 / 0 | 10 | 9 |
| Staff and sales targets | 7 | 38 | 5 / 2 / 0 | 7 | 5 |
| Stock and balances | 10 | written | 10 / 0 / 0 | 10 | 9 |

- **The staff pool is nearly empty for us:** 7 of its first 45 fit, so all 105 would give about 16, not 40.
- **The two answers agreed on all 37.** The comparison was tested: it notices a missing row and one number off by 3% in each of the 37, no query was a copy of the other, and the likely wrong query gives another result in 33. The agreement
  shows that the questions are clear to this model. It may also mean that they are easy, and both answers come from the same model.
- One stock question was taken out because a remark about it was seen by the session that runs this. 36 remain closed.
- **Cost:** 24 minutes of model time in all, about a quarter of a million output tokens.

**The set, 25 December 2026: 312 questions, closed.** Counts only, as before.

| Area | Aim | Closed |
|---|---|---|
| Sales, products, customers | 110 | 103 |
| Ledger and budget | 100 | 120 |
| Stock and balances (written by a model) | 74 | 80 |
| Staff and sales targets | 16 | 9 |
| All | 300 | 312 (275 of them traps, by the checkers' reading) |

- **Aims changed after the first batch,** because the staff pool did not fit (above). The sales and staff pools are now used up.
- **Way here:** 361 written or adapted; 1 dropped by the checkers, 1 left open because the two answers differed, 1 taken out because a remark about it was seen, 46 taken out as repeats of another question. Writers cannot see each
  other's work, so blind sessions judged all 575 pairs with similar wording. The first of these sessions had judged only 210 of its 406 pairs; those 406 were given to five new sessions, which agree with it on 207 of the 210.
- **References:** all 312 give the same result when run again, and all agree with the second answer. The comparison notices a missing row in all 312, and one number off by 3% in all 308 that have a number to change.
- **One look at a model:** untrained Qwen4-35B, thinking on, with the definitions page and no checks, answered the first 36 once: 27 right, 9 silently wrong (25%; the 95% range is 12% to 42%). Wrong by area: sales 4 of 10,
  ledger 3 of 10, staff 2 of 7, stock 0 of 9. Because of the last figure the later stock questions were asked to be harder and from different people's view; the other areas went on as before. The 36 stay in the set. Neither
  questions nor answers have been read.
- **What 312 can show for C1:** 4% mended against 0.5% broken is found with probability 0.83, 6% against 1% with 0.92, 4% against 1% with 0.60.
- **Fingerprint** (SHA-256) of the question file with its references: `9740b2153e2a37ab71fc6efa046b85a8a28b989778e3879e318b1f987f3220aa`. All four files are in `eval/newq/FROZEN.sha256`.

**Twenty for a person to read, 25 December 2026.** Drawn at random by area (`set_aside.py`: sales 7, ledger 8, stock 5) and taken out of the set, as they now count as opened. **292 questions stay closed:** ledger 112, sales 96,
stock 75, staff 9. New fingerprint of the question file: `5509552b7270cc6859c9e3b2bf515e8f72a7031d8aa5b6fec2de95b4e5bcab91`. Chances for C1 with 292: 0.79 for 4% against 0.5%, 0.90 for 6% against 1%.

**The gate on the practice set, 25 December 2026: passed, narrowly.** Checks and coverage step (`eval/prompts/coverage.md`, first version) after the saved answers of Qwen4-35B, 158 questions, two runs:

| | Right | Silently wrong |
|---|---|---|
| No steps | 122, 118 | 36, 40 |
| Checks | 124, 119 | 34, 39 |
| Checks and coverage step | 131, 125 | 27, 33 |

- **17 of 316 answers mended (5.4%; at least 5% was asked, so 16), 1 broken (0.3%; at most 1%).** The checks mend 3, the coverage step 14. By question, 13 have fewer silent errors over the two runs and 1 has more.
- **None of the 17 only changes a label:** all are other numbers or other rows. Most of what stays wrong is not reached by either step.
- **The broken one:** in its coverage reply the model ran a lookup of account names, and the harness took that lookup as the new answer. Left as it is, because the step is not changed after the gate.
- **How far to trust it:** the checks were made from these questions, and 24 of the 316 answers had been tried with this same prompt before. The prompt was not changed after that.
- **Cost:** 320 coverage calls, about 118 s each; 5.2 hours at two at a time.
- **Since then** `main` has the fixes for the three Pipette gaps. The SQL checks answer the same on all 395 different queries of these runs.

**Frozen for C1, 25 December 2026, before any of its answers.** The user approved the run.

- **What:** the files in `eval/newq/C1_FROZEN.sha256`: the compiler built from `1f1a2bb`, harness, executors, prompts, scorer, the test (`eval/newq/c1_test.py`) and the closed set with its definitions. The run script compares
  them before every step and stops if one has changed.
- **Model:** Qwen4-35B (Q4_K_XL), untrained, thinking on, temperature 0, at most 16,000 tokens a reply, two questions at a time.
- **Order:** run 1 (first answers, then checks and coverage step on them), then run 2 in the same way. All 292 first answers are new: the 36 of the earlier look are not reused.
- **Only the model's backend failing is retried.** A question that still has no answer after three tries is left out of all versions, and the number is given.
- **C2 and C3 are not part of this run.** The set stays closed for them until C1's result is written down and the user has decided about them.
- **Counts only,** also during the run. No total is looked at before both runs are complete.

**A slip during the run, 26 December 2026.** A count over the `source` field printed text: in 107 of the 292 closed questions a writer had put the public question it was adapted from there, not the name of the set. Whoever
works on Pipette has now seen those 107 public originals, but none of the closed questions, their references or a model's reply. C1 is not affected, as everything was frozen and running. For later work on the language it is a small leak, and it is to be stated beside C2 and C3.

## 10. Order of work and cost

| Step | What | Needs |
|---|---|---|
| N1 | Load the database, repair the dates, write description and definitions | this machine |
| N2 | Draw, adapt, check and answer the questions; commit the hash | many model sessions, the largest cost. The first batch of 40 comes first |
| N3 | Continue from saved answers in the harness; build and tune the coverage step on the practice set; the gate | Qwen4 |
| N4 | Freeze and run | Qwen4: from the pilot's speed, about 1.5 hours a run for SQL and 6 for Pipette, two questions at a time. Two runs each. Sonnet once |
| N5 | Report, then open the set | |

N1 and N2 do not depend on N3 and can go first. The three gaps in Pipette found by T2 should be closed before the freeze.

**C1, first result, 26 December 2026, before the recheck of the references.** Both runs are complete, 292 questions each, and all locked files are unchanged. Qwen4-35B, thinking on, SQL; every version starts from the same first answer.

| | Run 1: right | silently wrong | failed | Run 2: right | silently wrong | failed |
|---|---|---|---|---|---|---|
| Neither step | 223 (76.4%) | 68 (23.3%) | 1 | 228 (78.1%) | 63 (21.6%) | 1 |
| Checks | 225 (77.1%) | 66 (22.6%) | 1 | 229 (78.4%) | 61 (20.9%) | 2 |
| Checks and coverage step | 247 (84.6%) | 44 (15.1%) | 1 | 247 (84.6%) | 43 (14.7%) | 2 |

- **The rule of §7:** over both runs, 42 questions have fewer silent errors with both steps and 2 have more (sign test, p < 0.0001), and there are 43 more right answers. C1 holds on the references as they were.
- Of 584 answers, 45 went from silently wrong to right, 2 from right to silently wrong, 1 from silently wrong to failed.
- It also holds without the differences that are only a label (41 against 2), without the 75 stock questions written by a model (27 against 1), and for the ledger (20 against 1), sales (7 against 0) and stock (15 against 1). The 9 staff questions show no difference.
- **Nearly all of it is the coverage step.** The checks alone mend 4 of the 131 silent errors in the two runs.
- 93 questions have a wrong answer in at least one version. They are being answered again by two blind sessions each. The verdict is the result after that.

**C1, verdict, 26 December 2026: it holds.** Eight blind sessions answered the 93 questions again, each question twice. On 92 both gave the reference's result, on one only one of the two did. **No reference changed,** so the
table above stands: with the checks and the coverage step, 87 of 584 answers are silently wrong instead of 131, a third fewer, and 494 are right instead of 451.

- The sessions could not see the references: every file they tried to reach was in their own folder, and no query of theirs has the text of a reference.
- They noted that 20 of the 93 questions can be read in two ways. Without those, 37 questions have fewer silent errors and 1 has more.
- The kinds of trap that make up more than 15% of the set are currency (61) and the version of a record (61), sorted by another blind session (`briefs/kinds.md`). Without either one: 32 against 1.
- The 36 questions without a trap show the same direction (3 against 0), too few to say more.

What this does not show:

- **The rechecking sessions are of the model that wrote the references** and had the same brief and documents. A misreading that model always makes is not found. No person has checked the answers.
- **It is not known how much is owed to the list of conditions,** and how much to a second look of any kind. A version that only asks "check your query again" was not run.
- One model, one database, SQL, and long questions that state every condition. The step adds about two to three minutes to an answer.
- About one answer in seven is still silently wrong.

The set stays closed for C2 and C3 until the user decides on them.

**Is it the list, or the second look? Fixed on 26 December 2026, before the run.** On the practice set, the same saved first answers go through the checks and then through a plain second look, `eval/prompts/recheck.md`: "Read the
question and your query once more. Is the query right?" It shows the same rows and asks for the same ending; only the list of requirements is missing. Everything else is as in the practice run of the
coverage step: 158 questions, two runs, the same compiler, model and settings. Scored by `eval/newq/compare_prompts.py`, per question over both runs.

- **The list matters** if it leaves fewer silent errors on more questions than the plain look does (sign test, p < 0.05). Then the coverage step is what we build.
- **The plain look is enough** if it mends at least as many silent errors and breaks no more right answers. Then we build that, as it is shorter.
- **Anything between is undecided:** 158 questions show only a large difference. Then we build the coverage step, which is the one that has passed a test on closed questions, and say so.

The coverage step was chosen on these same questions, which favours it a little. The closed questions are not used.

**Result, 26 December 2026: the plain look is enough.** 316 answers, both runs complete; every answer had the same outcome after the checks in both versions.

| | No steps | Checks and list | Checks and plain look |
|---|---|---|---|
| Silently wrong | 76 | 60 | 55 |
| Right | 240 | 256 | 261 |
| Mended / broken, against no steps | – | 17 / 1 | 21 / 0 |
| Time and tokens an answer | – | 120 s, 3,168 | 70 s, 1,755 |

- The plain look mends at least as many and breaks no more, so by the rule above it is the one to build. That it is *better* is not shown: 9 questions have fewer silent errors with it and 5 with the list (p = 0.42).
- Without the checks' share, the list mended 14 and the plain look 18. They share 9: what each one catches is partly chance.
- So C1's gain comes from a second look at the query with the question and the rows, not from the list.
- The closed result (131 to 87) is the list's. The plain wording has not been tested on closed questions, and has to be before it is recommended.

**C1b: the plain look on the closed questions. Fixed on 27 December 2026, before the run.** The user agreed to it that day. Nobody working on Pipette has read these questions, the answers or the replies. The plain text was chosen
on the practice set. C1's results for no steps and for the list are known, so the rule below is written against known numbers; only the plain look's are not.

- **What runs:** C1's saved first answers (292 questions, two runs) go through the checks and then through `eval/prompts/recheck.md`, with C1's compiler, model, settings and runner. Locked files: `eval/newq/PLAIN_FROZEN.sha256`. The run
  stops if one changes. No result is looked at before both runs are complete.
- **It passes** if all three hold, over both runs (`eval/newq/plain_test.py`):
  1. C1's own test: fewer silent errors than without steps, on more questions than more (sign test, p < 0.05), and no fewer right answers.
  2. At most 2% of the answers more are silently wrong than with the list: at most 98 of 584 (the list left 87).
  3. At most 2% fewer are right than with the list: at least 483 (the list gave 494).
- **How sharp that is,** by a simulation with the practice questions' differences: if the two are equally good, condition 2 holds in 98 of 100 tests; if the plain look leaves 2% more silent errors, in 46; if 4% more, in 1.
- **Then:** if it passes, `--review` sends the plain text for SQL too. If not, SQL keeps the list. The time an answer takes is reported, and is not part of the rule.
- **References** are C1's, after its recheck. If the plain look gets a question wrong that every version in C1 got right, its reference has not been rechecked. The number of such questions is reported.

**C1b, result on 27 December 2026: it passes, narrowly.** Both runs complete, 292 answers each, no faults, no locked file changed.

| of 584 | right | silently wrong | failed | mean time and tokens of the second look and its repairs |
|---|---|---|---|---|
| no steps | 451 | 131 | 2 | |
| checks | 458 | 124 | 2 | |
| checks + list (C1) | 494 | 87 | 3 | 155 s, 4,036 |
| checks + plain | 485 | 97 | 2 | 135 s, 3,204 |

- **Condition 1 holds clearly:** 34 questions with fewer silent errors, 2 with more (p < 0.0001). It mended 36 answers and broke 2; the list mended 45 and broke 2.
- **Conditions 2 and 3 hold by one and two answers:** 97 against a limit of 98, 485 against 483. Against the list it left fewer silent errors on 6 questions and more on 16 (p = 0.053).
- **The checks were run again, with the model's repairs.** They left 124 silent errors this time and 127 in the list's run, so the plain look started 3 ahead, more than the one answer it passed by. After the checks it left 27 fewer, the
  list 40 fewer.
- **The practice set had it the other way round,** 55 silent errors for the plain look and 60 for the list. Over both sets together it is 152 for the plain look and 147 for the list, of 900. So the two
  are close, and on the closed questions the list was, if anything, better.
- **References:** 2 questions are wrong with the plain look and right in every C1 version, so theirs were never rechecked. That could move it by a few answers, not change the picture.
- **What it settles:** a second look at the query with the question and the rows works on closed questions in either wording. It does not show that the plain wording is as good as the list in SQL.
- **SQL keeps the list,** decided by the user on 27 December 2026. This departs from the rule, which said to switch: the limit was met by one answer, the list left fewer silent errors here, and the plain text saves only 20 seconds a reply.
