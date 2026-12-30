# A note in the second look: what the answer covers

Written on 29 December 2026, before any answer was made with the note.

**Why.** In the full practice run (eval/pilot/PRACTICE.md on `eval/facts-pilot-data`) 19 of Pipette's 38 real errors were programs that left out one
condition: the location, or goods as against services. The plain second look rarely noticed.

**The note.** A person marks the choices that matter in a database: here the place (distribution center or showroom) and the kind of product (goods or
services). When a program that works passes the checks but neither restricts nor shows a marked choice, the second look says so, between the answer's
rows and "Is the program right?":

    The program does not say which of these it is about, so its answer covers all of them:

    - place: both the distribution center (SPK) and the showroom (SHOW)

    If the question is about only some of them, the program needs that condition. If it is about all of them, nothing is missing here.

The note never sees the question. `newq/covers.py` finds the programs by their text; the tool itself would use the columns the compiler resolved.

**Which answers.** The programs of the full practice run after the checks: 158 questions, two runs. 77 of the 316 answers get a note (40 questions;
place 40 answers, kind of product 37). The other 239 are asked exactly what they were asked before, so their saved results stand. For the 77 the saved
conversation is continued, and the note is the only difference (checked: all 77 requests are the saved ones once the note is taken out).

| The 77, after the second look without the note | |
|---|---|
| right | 54 |
| wrong in labels or order only | 4 |
| real errors (wrong in content; none failed) | 19 |

**Settings.** Qwen4-35B, thinking on, temperature 0, 16,000 tokens, the same tool as in the full run, the question about another number of columns on.

**The rule.** A real error is an answer that is wrong in content or that failed.

- **Passes:** at most 11 real errors among the 77, and at most 2 of the 58 answers that were right or wrong only in labels become real errors. All 316
  answers would then have at most 30 real errors, the line for "closed" in PRACTICE.md.
- **Helps, not enough:** 12 to 15 real errors, with the same limit on harm. Read the replies before deciding anything.
- **Fails:** 16 or more, or more than 2 spoiled.

Also reported, without a rule: each mark apart, how often a condition was added where the question did not ask for one, and the time.

**What a pass would not show.** The two marks were picked after reading the errors on these same questions, so the gain is flattered. The 58 answers
that need no change measure the harm fairly. A pass means it is worth building; how much it helps elsewhere needs other questions.

## Result (29 December 2026)

**Passes:** 2 real errors among the 77 (19 without the note), none spoiled.

| The 77 | right | labels or order only | real errors |
|---|---|---|---|
| before the second look | 49 | 4 | 24 |
| after it, without the note | 54 | 4 | 19 |
| after it, with the note | 68 | 7 | 2 |

- Place: 12 real errors to 0, of 40 answers. Kind of product: 7 to 2, of 37. 10 questions better, none worse (p = 0.002).
- Every place or kind condition the model added is one its question names. 48 final programs still leave the choice unsaid. 46 of them have no real error, but in 5 the question says goods and the answer is right only because no service reached it. The other 2 are sales-14 in both runs, answered NO CHANGE.
- 116 s per second look, against 148 s for the same answers without the note.
- No faults; the locked files were unchanged at the end.
