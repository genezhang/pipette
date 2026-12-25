# New test questions

**Status:** proposal, 25 December 2026. Nothing is built and no question is written. Decisions in §9.

## 1. Why

Since the pilot we have changed Pipette's checks, its texts and our ideas about what goes wrong, all by reading the same 158 questions. A gain
measured on them may only mean that we learned those questions. From now on **the 158 are the practice set**: anything may be tried on them, and no
claim rests on them. Claims need questions nobody has worked on, and a database we have not tuned to.

Three things from the pilot shape this plan:

- **The gains we expect are small.** The note on empty-looking answers reaches 11 of the pilot's 193 silent errors. Conditions left out, which a "did I cover every
  condition?" step is aimed at, are about 17 of Qwen4's 84. Together they might mend about 4% of all answers.
- **Two runs of the same setup already differ.** Qwen4 is silently wrong in one run and not in the other on 23 or 24 of 158 questions in SQL, and on 35 in Pipette. This noise is larger than the
  gain.
- **About 25 of Qwen4's 84 silent errors are right numbers in another form:** "Goods / Hydration" for "Hydration", empty for 0, a cent off. The questions did not say
  which form they wanted.

## 2. What it should settle

| | Claim | Compared | Can 300 questions show it? |
|---|---|---|---|
| **C1, main** | The checks and the coverage step lower the share of silently wrong answers | SQL with and without them, from the same first answer | yes, from about 4% of answers mended |
| C2 | Written definitions help on a new database | SQL with the schema alone, and with definitions | yes, if the effect is near the pilot's |
| C3 | Pipette is silently wrong less often than SQL | both with definitions and with their checks | only a large difference, about 10 points |

Only C1 decides anything. C2 and C3 are reported with their intervals. The model is Qwen4-35B, untrained, thinking on. Sonnet answers once for reference: it was silently wrong on about
5% in the pilot, too few to show a drop.

## 3. How many questions

**300.** Chance of a significant result (two-sided sign test at 5%, 3,000 simulated tests each):

| Answers mended / broken | Same first answer: 200 questions | **300** | Separate runs: 200 | 300 |
|---|---|---|---|---|
| 9% / 1% | 0.97 | **1.00** | 0.60 | 0.78 |
| 6% / 1% | 0.74 | **0.91** | 0.28 | 0.43 |
| 4% / 0.5% | 0.56 | **0.81** | 0.16 | 0.24 |
| 2% / 0.25% | 0.14 | **0.37** | 0.07 | 0.09 |

- **The same first answer** is what makes C1 affordable. Checks and the coverage step act after the model has written a query, so both arms start from one saved first
  answer and differ only from there on. In separate runs the noise of §1 (taken as 7% each way) hides the gain. The harness needs a small addition to continue from saved answers.
- **C3 cannot share an answer,** so it has the power of the right-hand columns.
- A gain of 2% will not be shown by any set we can afford. For the note on empty-looking answers alone we therefore report how often it appears, and how often the model then mends its query.

## 4. The database: AdventureWorksDW

Microsoft's sample warehouse of a bicycle maker. The script and all data are in
[microsoft/sql-server-samples](https://github.com/microsoft/sql-server-samples/tree/master/samples/databases/adventure-works/data-warehouse-install-script) under the MIT licence.
We checked the files on 25 December 2026:

| What it has | Why it matters |
|---|---|
| 29 data tables, about 121,000 sales lines from December 2010 to January 2014, resellers and web apart | business analytics, which the pilot had little of |
| A general ledger of 39,409 rows: 34,563 actual, 4,846 **budget**; 14 organisations, some partly owned | budget counted as actual is the warehouse form of "drafts counted" |
| 776,286 rows of daily **stock balances** | adding balances up over time hardly occurred in the pilot |
| 606 product rows for 504 products. 77 have **several versions**, all with different prices, and 29% of sales lines are on an old version | history tables, also untested so far |
| Order, due and ship dates; six or more currencies with daily rates; sales targets by quarter | several dates per row, conversion |

**Neither the schema nor the data is ours,** so neither can be shaped to our rules. That is better than the pilot, where the data was.

What we have to handle:

- **The version dates are broken.** Microsoft moved the start dates forward and not the end dates, so all 200 closed product versions end before they start. The loader sets each end date to the day
  before the next version starts. This is the only change to business data, and it is stated in the description.
- **Meanings nobody documents,** such as the currency of a sales amount. The definitions page says which reading we use only where the files support it. Questions that hang on anything else
  are dropped.
- **Models know this database.** Its schema is all over the web. The questions are new, and both arms of every comparison gain alike, but the absolute scores may flatter the models. We say so beside
  them.
- **One database.** A gain here is a gain on one warehouse. §8 has the wider check.
- The script declares 44 foreign keys, and we keep them. Warehouses with undeclared or repeated keys stay untested.

It is loaded into PostgreSQL 17 by a script of ours. The CSV files stay outside the repository.

**Considered and not picked.** *A new Odoo company:* same schema and definitions as the pilot, and our own data again. *AdventureWorks, the transactional one:* no balances and no budget. *BEAVER:* built
on private warehouses, and we found no licence. *BIRD:* its questions are in every model's training, and a tenth or more of its answers are wrong.

## 5. The questions

**Where they come from.** As in the pilot, from questions real users asked, adapted to our database. None used or drawn for the pilot is used again.

| Area | Drawn from (still unused) | Draw | Keep about |
|---|---|---|---|
| Sales and customers | Spider 2.0-lite on sales (85), EntSQL Management (69) | 154 | 113 |
| Finance, budget | EntSQL Finance (304) | 120 | 88 |
| Stock and balances | EntSQL Treasury (392) | 100 | 73 |
| Staff and sales targets | EntSQL Human Resources (124) | 36 | 26 |
| | | **410** | **300** |

The pilot kept 158 of 217, or 73%. If fewer survive, more are drawn at random from the same pools; Sales has none left, so its shortfall goes to the other areas. EntSQL is CC BY 4.0 and Spider 2.0
is MIT, so the adapted questions can be published with their source ids, once they have been used.

**Who does what.** Each role is a separate session. None sees our rules, checks, results or the pilot's questions.

1. **Describe.** One session writes the description, another the definitions page, before any question exists.
2. **Adapt.** Writers see a source question and the description. Wording and intent stay; names and dates become this company's.
3. **Check.** Someone else decides whether the question has one right answer, and marks it as a trap if a likely wrong query gives another result.
4. **Answer twice.** Two sessions write the reference separately. Where they differ, the question is settled from its own words and the data, or dropped, before any model runs.

**Every question states its form:** which name to show, 0 or empty where there is nothing, how to round, and what to do with ties. The form is stated as an office user would.

**What we do not do:** pick questions because a rule of ours would catch them, or add some to bring in a mistake. How many traps of each kind came up is reported. If one kind makes up more than 15%
of the set, C1 is also given without it.

**A person's look.** All roles above are sessions of one model family and may share blind spots. If the user reads 20 random questions with their answers, that is the only outside check we have. They
then count as opened and are left out of C1.

## 6. Kept closed

- The questions and answers lie outside every repository, and only their hash is committed, before any model runs.
- Whoever works on the language or the checks does not read them, nor the models' answers to them. The scorer prints counts only.
- **Everything is frozen first:** compiler, prompts, coverage step, definitions and scorer, by commit. The coverage step is tuned on the practice set alone.
- **A gate.** If checks and coverage step together do not mend at least 3% more answers than they break on the practice set, C1 is not run. The set stays closed for the next idea.
- **It is used once.** After the results are written down it may be read, and from then on it is practice material too.

## 7. Scoring

- *Right*, *silently wrong* or *failed*, with the pilot's lenient comparison, plus two rules: empty and 0 count as equal, and so does a difference of up to one cent in an amount. Answers that need these two rules
  are counted apart as *form only*. Labels must match, as the question names them.
- **C1.** Each question is answered in two runs. Per question we count the silently wrong answers over both runs, with and without the steps, and take a sign test over the questions that
  differ. **It holds if** p < 0.05 for fewer silent errors, **and** right answers do not fall. A step that only turns silent errors into failures passes on the first count, so failures are shown
  beside it.
- Reported beside it: right, silent and failed for every arm and area; every right answer that a step broke; repairs and tokens.
- **Wrong references.** After the run, each question where every arm gave the same "wrong" answer goes to two fresh sessions that are not told whose answer is whose. If both say the reference is
  wrong, it is corrected for all arms. Results are given before and after, and C1 is judged on the corrected ones.

## 8. Later: the wider check

LiveSQLBench's test half has 203 questions on 11 databases, written by others, and we have never opened it. It stays closed. It is the right check for a finished version, just before a claim in a paper, and it can
be used only once.

## 9. Decisions to make

1. **AdventureWorksDW as the new database?** *Pick: yes.*
2. **300 questions?** 200 cost a third less, but would miss the gain we expect nearly half the time. *Pick: 300.*
3. **C1 as the only claim that decides?** *Pick: yes.* Pipette against SQL needs a larger difference than we now expect to see.
4. **Keep LiveSQLBench's test half closed for now?** *Pick: yes.*
5. **Will the user read 20 questions?** Optional.

## 10. Order of work and cost

| Step | What | Needs |
|---|---|---|
| N1 | Load the database, repair the version dates, write description and definitions | this machine |
| N2 | Draw, adapt, check and answer the questions; commit the hash | many model sessions, the largest cost. A first batch of 40 shows how many survive and what it costs |
| N3 | Continue from saved answers in the harness; build and tune the coverage step on the practice set; the gate | Qwen4 |
| N4 | Freeze and run | Qwen4: from the pilot's speed, about 1.5 hours a run for SQL and 6 for Pipette, two questions at a time. Two runs each. Sonnet once |
| N5 | Report, then open the set | |

N1 and N2 do not depend on N3 and can go first. The three gaps in Pipette found by T2 should be closed before the freeze.
