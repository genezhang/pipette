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
