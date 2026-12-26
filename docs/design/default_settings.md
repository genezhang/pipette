# Default settings: say it once

Status: proposal, 26 December 2026. Nothing here is built.

A company settles some things once: a "top 5" with a tie for fifth place shows six, amounts have two decimals, a month is written
2026-05. Today every question or every program has to say so again. This note puts such choices in the catalog as defaults that a
program can override. It also proposes to ask for a tie rule only when rows really tie.

## 1. What it costs today

Pipette refuses `take 5 by revenue desc` when rows *could* tie, until the program says what to do. We looked at Qwen4-35B's saved Pipette
runs on the 158 practice questions, two runs with definitions in the catalog and two without:

| | Without definitions | With definitions |
|---|---|---|
| Questions with a refusal for a missing tie rule, per run | 31, 26 | 14, 20 |
| Programs refused for that and nothing else, both runs | 32 of 57 | 26 of 34 |

We added `ties: keep` to the 91 programs (the first such refusal of each question) and ran them with today's compiler. 60 gave an answer; the others
have further errors, or failed in the database.

- **A tie at the cut happened in 3 of the 60.** The other 57 refusals were about something that was not in the data.
- **Accuracy stays the same.** 38 of the 60 were right, and the runs themselves ended right on 38 of these 60. Three answers were gained, three lost.
- **An attempt is saved.** The one after such a refusal took 22 seconds at the median, 54 on average.

The three real ties:

- Two are the same question, "what is the highest number in a day?", written as `sort n desc | take 1 | keep n`. With `ties: keep` it gave
  the number nine times. The tie does not matter there (§3, rule 1).
- One asks for ten rows and got eleven. The program had rounded the ratio before ranking, so the tie was its own doing.

**Models mostly write `break`:** 107 times against 3 for `keep` in the runs with definitions, 92 against 5 without. The first example in our prompt uses
`break`, which may be why. It is safe, because the check `tie_changes_answer` withholds the answer if other tied rows would change it, but it costs one more attempt then.

## 2. What goes in the catalog

```json
{"defaults": {
   "ties": "keep",
   "form": [
     "Amounts have two decimals, percentages one. Rank and compare before rounding.",
     "Write a month as 2026-05 and a quarter as 2026 Q2.",
     "List products without sales only if the question asks for all products."
   ]}}
```

| Field | Values | Who acts on it |
|---|---|---|
| `ties` | `keep` or `error` | the compiler |
| `form` | sentences | the model; `describe` prints them under "Unless the question says otherwise" |

All of it is optional.

- **Empty values in a sort need no setting.** Pipette already puts them last in both directions, and `nulls: first` overrides it. A default of `first` would
  bring back the trap this removed: a "top 5" made of rows without a value.
- **`break` cannot be a default.** Which columns break a tie differs from table to table.
- **Rounding is a sentence for now.** It depends on whether a number is money, a share or a count, which the catalog does not know yet
  (`column_facts.md` plans units).
- **Showing items without activity, and counting an empty value as 0, are not settings.** The first is a different join. The second changes sums and
  averages, so each program decides.

## 3. The tie rule

In this order:

1. **No rule is needed where a tie cannot show:** every column of the answer, and every later sort key, is one of the `take`'s own sort
   expressions. Tied rows then look the same, so `take n` takes exactly n and says nothing. A stated rule is still followed.
2. **A stated rule is followed,** as today.
3. **Nothing stated: the data decides.** The compiler adds the check it already has for `ties: error`. If no rows tie at the cut, the answer is
   shown. This replaces today's refusal before running, for everybody, with or without a default.
4. **Rows do tie, and the catalog says `keep`:** all tied rows are shown, with a note: `6 rows instead of 5: rows tie at the cut (default ties:
   keep)`. Only if the taken rows are the answer: the `take` is in the program's main pipeline, and after it come only `keep`, `sort` and a `derive`
   that looks at one row at a time. No default is used
   - before a `group`, a `join`, a window (`sum(n) over ()`) or `scalar`, where one more row changes other numbers;
   - inside `in (...)`, `has`, `let` or a branch of `fork`;
   - if the tied rows have no value in the sort key. `take 40 by ended_on desc` would otherwise return every row without a date.
5. **Rows do tie, and none of that applies:** the answer is withheld with today's three suggestions. If a sort key is rounded, the message says so first.

**Is rule 3 a step back?** A program that ran today can be stopped tomorrow, when two rows tie. That is already how Pipette treats empty values,
and for the same reason: a check on the data is exact, and a refusal in advance is mostly noise (`pipette.md`, P12 and the rule on nulls). P5
stands: a tie that changes the answer is never passed over in silence.

**What the default costs.** If the question says "exactly ten" and the model does not, the answer has eleven rows and a note.

**Still to build for the note:** the check says today *that* rows tie, not how many more were returned.

## 4. When the model writes SQL

The compiler does not change SQL text, so a default cannot be applied to it.

- `describe --lang sql` gives `form` as it is, and `ties` as a sentence with its SQL: `FETCH FIRST 5 ROWS WITH TIES`.
- The check `tie_at_cut` already works on the data. It would name the company's rule in its advice. What it refuses stays the same.

## 5. How we will know

1. **Before any model runs:** replay the saved programs, and those of the reviewers. No answer that is right today may become wrong, and the question of §1
   must give its number once.
2. **With Qwen4,** the 158 practice questions, two runs before and two after: attempts per question, refusals for ties, right and silently wrong answers.
   We expect fewer attempts and the same accuracy. If silent errors go up, the refusal comes back.

Order: rules 1 and 3, then `ties` in the catalog with rule 4, then `form`.

## 6. Decisions

1. **Ask for a tie rule only when rows really tie (rule 3)?** Proposed: yes. This brings most of the gain, and no one has to set anything.
2. **Recommend `keep` as the company default?** Proposed: yes. It hides nothing and explains the extra row. A catalog has none until someone sets it.
3. **No setting for empty values?** Proposed: yes, for the reason in §2.
4. **Rounding and similar as sentences first?** Proposed: yes, and enforced rounding once columns have units.
