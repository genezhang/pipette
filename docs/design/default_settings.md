# Default settings: say it once

Status: proposal, 26 December 2026. Nothing here is built.

A company settles some things once: a "top 5" with a tie for fifth place shows six, amounts have two decimals, a month is written
2026-05. Today every question or every program has to say so again. This note puts such choices in the catalog as defaults that a
program can override.

## 1. What it costs today

Pipette refuses `take 5 by revenue desc` when rows can tie, until the program says what to do. We looked at Qwen4-35B's saved Pipette
runs on the 158 practice questions (two runs with a text catalog, two without):

| | Without definitions | With definitions |
|---|---|---|
| Questions with a refusal for a missing tie rule, per run | 31, 26 | 14, 20 |
| First such refusals where nothing else was wrong | 32 of 57 | 26 of 34 |

We then added `ties: keep` to those 91 programs, ran them, and compared them with where the run ended after its repairs:

- **60 ran.** 38 were right; the runs themselves also ended right on 38 of these 60. The default gained three answers (two that had ended in
  failure) and lost three.
- **So it saves an attempt, not an error.** The attempt after such a refusal took 22 seconds at the median, 54 on average.
- **A tie at the cut really happened in 5 of the 60.** The refusal is nearly always about something that did not occur.
- **Two of the three losses are one design fault** (§3, rule 2). The third has nothing to do with ties.

When the model does state a rule, it nearly always picks `break`, which drops tied rows: 107 times, against 3 for `keep`, in 316 answers.
Nobody reading the answer sees that rows were dropped.

## 2. What goes in the catalog

```json
{"defaults": {
   "ties": "keep",
   "nulls_in_sort": "last",
   "says": [
     "Amounts have two decimals, percentages one. Rank and compare before rounding.",
     "Write a month as 2026-05 and a quarter as 2026 Q2.",
     "List products without sales only if the question asks for all products."
   ]}}
```

| Field | Values | Who acts on it |
|---|---|---|
| `ties` | `keep` or `error` | the compiler |
| `nulls_in_sort` | `last` or `first` | the compiler |
| `says` | sentences | the model; the compiler only passes them on |

- **All of it is optional.** Without `defaults` everything works as today, refusals included.
- **`break` cannot be a default.** Which columns break a tie differs from table to table, and it hides rows.
- **Only two settings are enforced,** because only these two have one meaning everywhere. Rounding depends on whether a number is money, a
  share or a count, which the catalog does not know yet (`column_facts.md` plans units). Showing an item without activity is a different
  join, not a setting. Counting an empty value as 0 changes sums and averages, so it stays a decision of each program.
- `says` is separate from `about`: `about` describes the business, `says` the form of answers. `describe` prints them under "Unless the
  question says otherwise".

## 3. Rules

1. **The program wins.** `ties: break(id)`, `ties: error` or `nulls: first` in a program replaces the default there.
2. **No tie rule is needed where a tie cannot show.** If the answer keeps only the columns it is sorted by, tied rows look the same, so `take n`
   is already one definite answer. "What is the highest number of orders in a day?", written as `sort n desc | take 1 | keep n`, returned the
   number seven times with `ties: keep`. This rule holds with or without a default, and can be built first.
3. **The default applies only where the taken rows are the answer:** after the `take` come only `keep`, `derive` and `sort`. If the rows go
   on into a sum, a join or a single value, one row more changes a number nobody sees change. There the program still has to say it.
4. **It is written out.** The canonical text of the program shows `ties: keep`, so a reader or a later step sees it.
5. **The answer says so when it mattered,** and only then: `6 rows: 2 tied for place 5 (default ties: keep)`. The check for a tie at the
   cut exists already.
6. **Nobody's default is still no default.** This does not weaken P5 in `pipette.md`: a person chose the setting for this database, and
   the answer shows it. It is the exception `column_facts.md` §2.3 makes for drafts.

**The cost of a default.** If the question says "exactly five" and the model forgets to, the answer has six rows and a note. A
refusal would have made it think again. In the practice runs this did not happen, but there were only five ties.

## 4. When the model writes SQL

The compiler does not change SQL text, so a default cannot be applied to it.

- `describe --lang sql` gives the settings as sentences, with the SQL for them: `FETCH FIRST 5 ROWS WITH TIES`, `NULLS LAST`.
- The existing checks `tie_at_cut` and `nulls_first` use the setting in what they advise. What they refuse stays the same.

## 5. How we will know

1. **Before any model runs:** replay the saved programs. Rule 2 and the default together must turn no answer that is right today into a wrong
   one, and rule 2 must cover the "seven times 3" case.
2. **With Qwen4,** the 158 practice questions, Pipette with and without `defaults`, two runs: attempts per question, refusals for ties, right and
   silently wrong answers. We expect fewer attempts and the same accuracy. If silent errors go up, `ties` goes back to being required.
3. **Shorter questions.** The dialog test (`dialog.md`) uses `says` for form, so its questions do not have to spell it out.

Each part is small. The order: rule 2, then `ties` and `nulls_in_sort`, then `says` in `describe`.

## 6. Decisions

1. **Which tie rule do we recommend to users?** Proposed: `keep`. It hides nothing, and the note explains the extra row. The catalog itself has none until
   someone sets it.
2. **Only two enforced settings at first?** Proposed: yes. Rounding follows once columns have units.
3. **Rule 2 for everybody, default or not?** Proposed: yes. It removes a refusal that never protected anyone.
