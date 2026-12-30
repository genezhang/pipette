# The note on fresh questions: settings and rule

Written on 29 December 2026, before any model saw the questions. The marks were chosen after reading errors on the practice questions, so the practice result (NOTE.md: real errors 19 to 2) flatters the note. Here it meets
questions that nobody had read when the marks and this rule were fixed.

**Questions.** Four blind sessions of another model wrote 80 questions about the practice company (stock, sales, buying, mixed; 20 each). They knew the tables, the descriptions and the definitions, not the note, the marks or any
result. Four other sessions checked them, and two more answered each on their own. Kept: the 77 where the checker's query and both answers gave the same rows. The reference answers of 29 of them cover everything on purpose and would get
a note themselves (place 22, kind of product 7), so the note is also sent where nothing is missing.

**It tests new questions, not another company.** The database, the definitions and the two marked choices are those of the practice set.

**Runs.** Qwen4-35B, thinking on, as in the practice runs, in both languages: first answers; checks and second look (SQL: the list; Pipette: the plain question); then the same second look with the note, for the answers that get one.
SQL uses the marks of NOTE_SQL.md, Pipette the note the tool itself writes (branch `feat/choices-note`). After the marks were locked, a code review added ways to pick out one product or one site (codes, ids, the transfer's name) to
Pipette's list, and changed the tool's rules for keys that are only kept for a join, and for comparisons it had not recognised. That was before anyone read a question, and it changed no note on the practice programs.

**Rule,** on the noted answers of both languages together (real error: wrong in content, or no answer):

| Word | When |
|---|---|
| does harm | more than 1 in 20 of the answers that were good without the note (at least 2) become real errors |
| second run needed | fewer than 8 real errors among the noted answers after one run; a second run is added and both are judged together. Still fewer than 8: undecided on the gain, no harm |
| helps on new questions | real errors fall by a third or more |
| no clear gain | anything else |

**Also reported, without a rule:** each language apart, all 77 questions with and without the note, and Pipette beside SQL. `fresh_test.py` computes all of it and prints counts only; the questions are read after that.

## Result (30 December 2026): no clear gain

One run, 77 questions in each language, no faults, locked files unchanged. The rule did not ask for a second run.

| Noted answers | Real errors without the note | With it | Mended | Spoiled |
|---|---|---|---|---|
| SQL (32) | 10 | 7 | 4 | 1 |
| Pipette (32) | 11 | 10 | 2 | 1 |
| Both (64) | 21 | 17 | 6 | 2 |

A fall of 19%, where the rule asked for a third, and p = 0.29. Not harm: 2 of the 43 good answers were spoiled, and 2 were allowed.

| All 77 questions | First answers: real errors | Second look | With the note |
|---|---|---|---|
| SQL | 29 | 19 | 16 |
| Pipette | 29 | 22 | 21 |

**The second look holds on new questions:** 17 mended (SQL 10, Pipette 7), none spoiled, p < 0.001 together. **Pipette is not ahead of SQL:** with the note it has fewer real errors on 4 questions and more on 9 (p = 0.27).

### Why the note did less (read after scoring)

- **Few errors were about the marked choices.** Of the 21 real errors among the noted answers, 4 were a left-out site or kind of product (`fa-05`, `fb-10`, each in both languages). The note mended 3 of them. On the practice questions it was 19 of 19, because the marks had been
  chosen from those errors.
- **The other 3 mended and the 2 spoiled answers have nothing to do with the note's content.** The model changed something else when asked again: a sign, a lookup replaced by the answer, a sort by time instead of day, a dropped filter.
- **One goods error got no note** (`fb-16`, Pipette): the program reads the ledger and never the product table, which the mark asks for.

### What the 37 real errors left are

Read by one person, not blind; the double counting and the extra suppliers were checked in the data, to the unit.

| Cause | Errors | Questions |
|---|---|---|
| A fact about this database the model did not know or use: goods between the sites pass through a transit location; reserved is not owed; orders are placed by a shop's contact persons; delivered quantities are net of returns; the variance has its own account | 12 | fa-06, fa-17, fb-07, fb-18, fc-10 (both languages); fb-15, fc-12 (SQL) |
| A condition of the question left out, not one of the marked choices but for two | 9 | fc-11, fc-14 (both: "suppliers we place purchase orders with"); fb-10 (SQL); fa-10, fa-16, fb-16, fc-06 (Pipette) |
| Showroom sales counted twice, as till sales and as stock moves | 6 | fa-09, fa-14, fc-17 (both) |
| Sign of a `_signed` column or of credits | 4 | fc-19 (both); fb-19, fd-05 (Pipette) |
| Order, form, or an extra row of zeros | 4 | fa-01 (both); fa-11, fd-20 (Pipette) |
| A condition on the outer join that does not restrict the sum (SQL); no answer (Pipette) | 2 | fc-07; fb-17 |

`fb-17` is partly our fault: the page says every table has `create_date`, but the catalog file for Pipette does not list it, so a right program was refused.

**Tried on the saved answers and not worth building:** a warning for a column that is never positive (35% of the flagged practice answers are wrong, 25% of all), and one for a `scalar` that does not name the outer row beside others that do (flags 34 right answers and 5 wrong).

The questions have been read now. They can serve for practice, not for another test of this kind.
