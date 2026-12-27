# The coverage step: check the answer against the question

Status: proposal, 26 December 2026. Nothing is built. §8 has the decisions.

Pipette's checks find what is wrong with a query whatever the question was: a join that repeats amounts, a value no row has. They cannot know that the question said "resellers only" and the query does not.
The model that wrote the query can. So after an answer has passed the checks, the model gets it back with one request: list every requirement of the question, name the part of the query that meets each one, and
mend what is missing.

Words used here: an answer is **silently wrong** if the query ran and nothing warned that its result is wrong. The **practice questions** (158) may be used to try things out. The **closed questions** (292) had not
been read by anyone working on Pipette, and the test on them was fixed beforehand. The **host** is whatever calls Pipette and the model: a script, an application, an agent.

## 1. What is known

Qwen4-35B with thinking on, writing SQL. Every version continues from the same first answer. Two runs each. (`docs/design/new_questions.md` and `eval/prompts/coverage.md`, both on the branch `eval/new-questions`.)

| | Answers | Silently wrong: no step | checks and coverage | Right: no step | checks and coverage |
|---|---|---|---|---|---|
| Practice questions | 316 | 76 | 60 | 240 | 256 |
| Closed questions | 584 | 131 | 87 | 451 | 494 |

The checks alone account for a handful of these. On the closed questions 42 have fewer silent errors with both steps and 2 have more.

**Compared with asking twice,** which we did not build (`ask_twice.md`): there, silent errors among the answers shown had to fall to 60% and did not. Here they fall to 66% on the closed questions and 79% on the
practice questions, so this step is not stronger. The difference is that it mends answers, and that it hides none.

**What the 897 replies did,** both sets together (three first answers had failed and got no step). These counts were made after the results were known: they describe, they do not prove.

| | Replies | Silent error mended | Right answer broken | Silently wrong at the end |
|---|---|---|---|---|
| Query not changed | 553 | – | – | 64 (12%) |
| Query changed, same rows | 233 | – | – | 51 (22%) |
| Query changed, other rows | 89 | 55 | 2 | 21 (24%) |
| No verdict: the reply ran into its length limit | 21 | – | – | 11 |
| Changed, but refused by the checks twice | 1 | – | – | 0 |

- **Whether the rows changed tells most.** Where they did, 55 of 89 answers were mended. Where they did not, the change was another way to write the same thing.
- **Most mended answers had a fault marked** (48 of 55 had MISSING or WRONG in the list). But a marked fault is often a false alarm: of 115 replies with one, 44 answers had been right already and stayed right.
- **"No change" is no guarantee:** about 1 in 8 of those answers is silently wrong.

**Not known:** whether the list matters or any second look would do (test V1, running); whether it works for Pipette programs, other models, agents or short questions. The closed test used one database, long
questions that state every condition, and references that were written and rechecked by one family of models.

## 2. Who does what

Pipette calls no models, and that stays so. It has the answer and the wording; the host has the question and the model.

| Pipette | The host |
|---|---|
| runs the query and its checks | asks the model for the query |
| adds the request to an answer that passed | sends it in the same conversation, where the model still has the question, the schema and the definitions |
| runs a changed query with all its checks | decides which answer stands |

## 3. What Pipette adds

**One option, `pipette run --review`,** for both languages. The result of a good answer then has one more field:

```json
{ "status": "ok", "rows": [ ... ], "review": { "text": "Your query runs. Before its answer is used, check it against the question. ..." } }
```

- `text` is the tested prompt with the number of rows and the first 8 of them filled in, each cell cut at 60 characters. For Pipette programs it says "program" and asks for a `pipette` block.
- **No `review`** where the answer is withheld, rejected or in error (the model has something to mend already), where it looks as if nothing matched (that note comes first, as in the test; the corrected query gets
  the review), and for `fork` and `readings`, also when the readings agree.
- The library has the same as `review_text(&RunOutput, lang, rows) -> Option<String>`.

**`--review-rows N`** changes how many rows are in the text. With `0` it gives their number and the column names, and leaves out the request to look at them. **This alone does not keep data from a model:** the result
still has `rows`, and notes may quote stored values, so a host with that need must send only `review.text`. Fewer rows than 8 have not been tested. Cells are data: a text in one may read like an instruction, and
the prompt says to treat them as data.

## 4. What the host does with the reply

The README gets this table. It is one round, not a loop; a second has not been tested.

| The reply, first match | Then |
|---|---|
| was cut off by a length limit | the first answer stands, and the check did not finish |
| has a line `NO CHANGE` outside a code block | the first answer stands |
| has a code block | the last one is the new query. Run it without `--review`. Refused: the model may mend it once. Still refused, or no query in the second reply: the first answer stands |
| anything else | the first answer stands, and the check did not finish |

**One difference from the test.** 59 replies had both a query and `NO CHANGE`, and the test ran the query. None of the 59 mended anything and one broke a right answer, so here `NO CHANGE` wins.

A new query whose answer looks as if nothing matched does not replace one with rows. The test accepted it; it happened 3 times, and all 3 were wrong before and after.

**What the person is told** depends on the rows, not on what the model says it did:

| | |
|---|---|
| Not changed, or the same rows in the same order | nothing |
| Other rows | "Changed after a check against the question", and the host keeps both answers. Not "corrected": 34 of 89 were not mended |
| The check did not finish | that it did not finish |

Never "verified".

## 5. Agents

An agent that calls Pipette as a tool cannot be given this text as it is. The text asks for a reply that ends in NO CHANGE or in a query, and an agent might show just that to the person. Pipette also cannot tell
which of an agent's queries is the answer and which only looks something up. That mistake occurred in the test itself: the one right answer broken on the practice questions was a lookup of account names that was
taken for the answer.

So an agent needs its own text ("if something is missing, call the tool again with the corrected query; otherwise answer") and must say which query is its answer. Neither is tested. This is a later step, with its own
test, and it is not switched on by default anywhere before that.

## 6. Not built, and why

- **Refusing a change that marks no fault.** It would have saved 2 right answers and lost 7 mended ones.
- **Checking that the parts the model names are in the query.** By a plain comparison of text, more than 40% of them are not, even where the query is right, and about half where it is wrong. That does not tell
  them apart.
- **Withholding an answer whose check did not finish.** About half of them are right.

## 7. Cost, and what is still to test

Two to three minutes and 3,000 to 4,000 tokens an answer on Qwen4-35B, three to four times the first answer. A reply that runs into the limit takes about nine minutes. So it is off unless asked for.

| Test | What it settles | Rule |
|---|---|---|
| **V1, running** | the list against a plain "is the query right?", after the same first answers, practice questions, two runs | fixed before the run in `new_questions.md`: the list stays if it leaves significantly fewer silent errors; the plain look replaces it if it mends at least as many and breaks no more right answers; otherwise undecided, and the list stays |
| **V2** | Pipette programs: the saved answers with definitions (`q4t_p1_r1` and `q4t_p1_r2`, 158 practice questions each), run again with today's compiler, repaired where it refuses them, then the coverage step. Programs with `readings` count as unchanged | the coverage step alone mends at least 13 of 316 answers (4%), breaks at most 3 (1%), and more questions get better than worse (sign test, p < 0.05). In SQL the step alone mended 14 and broke 1 |
| **V3** | an agent that calls Pipette as a tool, with the text of §5 | to be written with that text |

- **If the plain look wins V1,** the closed result is still that of the list. The plain text would then need its own closed test before the README recommends it.
- **If Pipette passes V2,** the README says so with its limits: practice questions only.
- **Short questions and dialogs** come with `dialog.md`. The prompt goes through "the question", so conditions carried over from an earlier step need other words. That pilot is too small to settle it.

## 8. Decisions

1. **An option on `run` that adds the text, with the conversation left to the host?** The others: only publish the text in the README, which is less work but every host fills in the rows its own way; or a command
   that calls a model, which ties Pipette to a provider and its keys. *Pick: the option.*
2. **Off by default?** *Pick: yes,* for the time it costs. Nothing for agents before V3.
3. **Tell the person when the rows changed, and otherwise say nothing?** *Pick: yes.*
4. **Build it now, and recommend it only for SQL until V2?** *Pick: yes.*
5. **Run V2 on Qwen4 next?** *Pick: yes.* About 12 hours on the test machine: the step took two minutes in SQL, and a reply in Pipette takes about twice as long.
