# The coverage step: check the answer against the question

Status: proposal, 26 December 2026. Nothing is built. §7 has the decisions.

Pipette's checks find what is wrong with a query whatever the question was: a join that repeats amounts, a value no row has. They cannot know that the question said "resellers only" and the query does not.
Whoever wrote the query can. So after an answer has passed the checks, the model gets it back with one request: list every requirement of the question, name the part of the query that meets it, and mend what is
missing.

## 1. What is known

Tested on Qwen4-35B with thinking on, writing SQL, always after the same first answers (`new_questions.md` on the branch `eval/new-questions`; prompt `eval/prompts/coverage.md` there).

| | Answers | Silently wrong before | after | Right before | after |
|---|---|---|---|---|---|
| Practice questions, two runs | 316 | 76 | 60 | 240 | 256 |
| Closed questions, two runs | 584 | 131 | 87 | 451 | 494 |

"Before" is without any step and "after" is with the checks and the coverage step; the checks alone account for a handful. On the closed questions the rule was fixed first and the result holds (42 questions better, 2 worse).

How the 897 replies ended, both sets together:

| The model's reply | Answers | Silent error mended | Right answer broken | Still silently wrong at the end |
|---|---|---|---|---|
| No change | 553 | – | – | 64 (12%) |
| Changed, and it had marked a requirement MISSING or WRONG | 115 | 48 | 0 | 23 (20%) |
| Changed, with nothing marked | 207 | 7 | 2 | 49 (24%) |
| No verdict: the reply ran into its length limit | 21 | – | – | 11 (52%) |
| A change the checks refused | 1 | – | – | 0 |

These counts were made after the results were known, so they describe and do not prove. Three things follow for the design:

1. **The step works by naming a fault.** 48 of the 55 mended answers had one marked.
2. **Most changes with nothing marked are only another way to write the query** (151 of 207 were right before and after). They cost time and little else, so they are accepted, not refused.
3. **How the reply ends says how far to trust the answer.** After "no change" about 1 in 8 is still silently wrong, after a change about 1 in 4 or 5, without a verdict about half.

**Not known:** whether the list matters or any second look would do (running, §6); whether it works for Pipette programs, for another model, or for short questions.

## 2. Who does what

Pipette calls no models, and that stays so. It has the answer and the wording; the host has the question and the model.

| Pipette | The host (an agent, a script, later the MCP tool) |
|---|---|
| runs the query and its checks | asks the model for the query |
| adds the request to a good answer | sends it in the same conversation, so that the model still has the question, the schema and the definitions |
| runs a changed query with all its checks | takes the answer, or the changed one |

## 3. What Pipette adds

**One option, `pipette run --review`,** for both languages. An answer with status `ok` then has one more field:

```json
{ "status": "ok", "rows": [ ... ], "review": { "text": "Your query runs. Before its answer is used, check it against the question. ..." } }
```

- `text` is the tested prompt with the number of rows and the first 8 filled in. The library has the same as `review_text(&RunOutput, lang)`.
- An answer that is withheld, rejected or in error has no `review`: there the model already has something to mend.
- `fork` and `readings` have none in the first version. There is no single answer to check.
- `--review-rows N` changes how many rows are shown. `0` gives the number of rows and the column names only, for a host whose model must not see the data. Only 8 has been tested, and the rows matter:
  a share of 100% in every row is what gave some faults away.

**What the host does with the reply,** written down in the README, as a table and not as code:

| Reply | Then |
|---|---|
| ends with `NO CHANGE` | the answer stands |
| has a query in a code block | run it, without `--review`. If it is good, it is the answer. If it is refused, the model may mend it once; if that fails too, the first answer stands |
| neither | the first answer stands, and the host should say that the check did not finish |

There is one round, not a loop. A second round has not been tested, and a model that is asked often enough will change something.

**In an agent** this needs no code at all. The text is part of the tool's result, the agent reads it and either answers or calls the tool again. The MCP tool, when it is built, adds the text to a first answer
by itself and leaves it out when the call says it is a corrected query.

## 4. What the person sees

A mended answer is an ordinary answer. The host may pass on how the check ended, in plain words: "checked against your question", "corrected after a check: the share was taken per customer", or "the check did
not finish". It must not say "verified": 12% of the answers the model confirmed were still wrong.

## 5. Not built, and why

- **Refusing a change that names no fault.** It would have saved 2 right answers and lost 7 mended ones.
- **Checking that the parts the model names are in the query.** It sounds like a check without a model, but models shorten what they quote. By a plain comparison of text, 42% to 46% of the named parts are not in
  the query even when the answer is right, against 51% to 53% when it is wrong. That does not tell them apart.
- **Asking only when something looks odd.** We have no sign that finds the wrong answers beforehand; that was the point of the step.
- **Withholding an answer that has no verdict.** Half of them are right.

## 6. What it costs, and what is still to test

About two minutes and 3,000 tokens an answer on Qwen4-35B, next to a first answer of about 40 seconds. A "no change" takes half as long as a change. So it is an option and off unless asked for.

| Test | What it settles | Where |
|---|---|---|
| **V1, running** | the list against a plain "is the query right?", same first answers. Rule fixed before the run, in `new_questions.md`: a clearly better list, or a tie, keeps the list; a plain look that mends at least as much and breaks no more replaces it | practice questions, two runs |
| **V2** | Pipette programs, continued from the saved answers of the comparison of 25 December. **Recommended for Pipette only if** it mends at least 5% of the answers and breaks at most 1%, as SQL had to | practice questions, two runs |
| **V3** | short questions, asked step by step | the dialog test (`dialog.md`), as an extra version |

If V1 replaces the list, §3 keeps its shape and only the text changes.

## 7. Decisions

1. **An option on `run` that adds the text, with the loop left to the host?** *Pick: yes.* The other way, a command that calls a model itself, would tie Pipette to a provider and its keys.
2. **Off by default on the command line, on in the MCP tool later?** *Pick: yes.* An agent should get it without asking; a script should not get slower text unasked.
3. **Show the first 8 rows, with `--review-rows 0` for data the model must not see?** *Pick: yes.*
4. **Build it now for SQL, and offer it for Pipette only after V2?** *Pick: yes.* The option would exist for both, but the README would recommend it only where it has been tested.
5. **Run V2 on Qwen4 next?** *Pick: yes,* after V1.
