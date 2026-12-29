# Definitions in the catalog

**Status:** agreed 23 December 2026. D1 (`time.md` TM-3) and D2 are built; `catalog check` and the rest of D3 are not.

**In short.** A catalog file can hold what a database means as well as what it contains: a few paragraphs about the business,
descriptions of tables and columns, and named definitions such as `invoiced_sales`. `pipette describe` shows them to the model,
and `pipette catalog check` finds the ones that no longer fit the database. The compiler enforces none of it.

One rule from the earlier designs should come with it: the time zone declaration, TM-3 of `time.md`. Pipette has no way to write "the
day in the company's time zone" (§5). The other rules wait, although the pilot reached the threshold agreed for them (§1, §8).

## 1. Why

**The pilot** (`eval/pilot/RESULTS.md`, on the branch `eval/facts-pilot-data`): 158 questions on two databases, in plain SQL.
Silently wrong answers on the 59 main questions, first and second run:

| Model | Tables, columns, keys and short value lists | With a description and a page of definitions |
|---|---|---|
| Sonnet 5.6 | 20, 19 | 3, 2 |
| Qwen4-35B, thinking off | 55, 53 | 38, 38 |
| Qwen4-35B, thinking on | not run | 15, 16 |

- **For Sonnet the text removed most silent errors.** For Qwen4 it removed 17 and 15 of the 59, and turning on thinking removed
  another 23 and 22.
- **One missing fact did most of the damage.** Without the text, about 39 of Sonnet's 49 answers with wrong numbers came from not knowing that
  times are stored in UTC.

- **What such a page easily leaves out** (test of 28 December 2026, `eval/pilot/WORDS.md` on the branch `eval/facts-pilot-data`). Six rules on words and names were added for
  Qwen4 with thinking on: "goods" are products that are not services, a category is shown by its short name, stock moves between the two locations by way of a transit
  location. They were written after reading its mistakes. On 52 questions, twice each, right answers went from 60 to 74 of 104, but the test missed its rule: nearly all of the gain is in labels. Answers wrong in
  content went from 25 to 26: 14 were put right and 13 others went wrong.
  - The model follows such lines. Queries on goods that ignored services went from 16 to 2 of 30, categories printed with their parent from 17 to 0 of 24.
  - It also follows them too far. A line on which name to *show* made it search for exactly that name and miss "Hand Warmers Pair". So say whether a line is about the result, about searching, or about the things asked for.

**The threshold for the larger set of rules was reached.** `column_facts.md` §5 says to go on when some model, told the definitions, is still
silently wrong on 15% of the questions. Qwen4 was, on 64% with thinking off and 26% with it on. We still propose to wait, because few of those errors
are ones the rules aim at (currency, units, time zones, fiscal dates): 7 and 6 of the 59 with thinking off, and none with it on. The pilot's plan had
said, before the run with thinking, to propose only rules whose causes remain. The causes were sorted by one reader who had seen the results.

**What the pilot does not tell us:**

- *Which part helped.* The model got a description of the company (21 and 8 KB) and a page of definitions (7 and 6 KB) together. Both mention UTC.
- *Whether it helps in Pipette.* Only SQL was tested.
- *Whether an ordinary page is enough.* Ours was written for the database, and it was tidy and complete.

**Why the catalog, and not a page beside it.** A page works, and nobody has to wait for this note to write one. In the catalog each description
belongs to its column, so a check can tell when the column is gone. The definitions are queries that run, so a check can tell when one
stops working. And there is one file to review and version. `pipette catalog --merge` already keeps fields it does not know (tested with the ones below).

## 2. What goes in the file

```json
{
  "about": [
    "Tamarack Trail Supply sells camping gear to shops in the US and Canada, online, and in one showroom.",
    "The fiscal year runs from 1 May to 30 April and is named after the year it ends in."
  ],
  "time_zone": "America/Los_Angeles",
  "tables": [
    {"name": "account_move",
     "description": "One row per invoice, bill, credit note or journal entry.",
     "columns": [
       {"name": "state", "type": "text", "description": "Only 'posted' counts."},
       {"name": "amount_untaxed", "type": "numeric",
        "description": "In the document's currency, and positive on credit notes too. For dollars with a sign use account_move.amount_untaxed_signed."},
       {"name": "create_date", "type": "timestamp without time zone", "stored_in": "UTC"}]}
  ],
  "definitions": [
    {"name": "invoiced_sales",
     "says": "customer invoices less credit notes, before tax, by invoice date",
     "also_called": ["revenue", "billed"],
     "pipette": "account_move | filter state = 'posted' and move_type in ('out_invoice', 'out_refund') | group : v = sum(amount_untaxed_signed)",
     "sql": "select sum(amount_untaxed_signed) from account_move where state = 'posted' and move_type in ('out_invoice', 'out_refund')"},
    {"name": "paying_customers",
     "says": "customers with a paid subscription on the day {D}",
     "sql": "select count(distinct customer_id) from subscriptions where paid_from <= {D} and (ended_on is null or ended_on > {D})",
     "params": {"D": ["date '2026-04-30'", "date '2025-12-31'"]}}
  ]
}
```

(The last definition belongs to the pilot's other database. It is here to show `params`.)

| Field | On | Meaning |
|---|---|---|
| `about` | the catalog | short paragraphs about the business: what it does, fiscal year, currency, what "today" is |
| `description` | a table, a column | what a reader has to know: which rows count, the currency or unit, the date to use, which name to show |
| `definitions` | the catalog | a list, each with a `name` and a `says` |
| `says` | a definition | the meaning in one sentence. Required, and enough on its own |
| `also_called` | a definition | words people use for it, shared with others if that is how people talk |
| `pipette`, `sql` | a definition | a whole query that computes it over all time, or for the values in `params`. Either, both or neither |
| `params` | a definition | example values for `{D}` and the like, used only by the check |
| `time_zone`, `stored_in` | the catalog, a column | from TM-3. The only fields here that the compiler acts on (§5) |

- **All of it is optional,** and a catalog with none of it works, and prints, exactly as today. `description` is not new: our evaluation
  files have it, and `describe` ignores it so far.
- **A definition is a whole query,** not a fragment such as `sum(amount) from invoice where ...`. That is what lets a check run it. The model adapts it:
  adds a date range, a group, a join.
- **Two languages, because one does not serve the other.** We wrote 14 of the pilot's definitions in Pipette and ran them beside the
  SQL. Twelve gave the same result, one of them after the change below. The two that failed need a time zone (§5). At least four were refused until a
  condition was added that SQL does not need (`account.account_type is not null`), and the SQL that Pipette generates is not something to learn
  from. Someone who uses one language writes only that one.
- **A correct value can be refused.** Showroom sales count `state in ('paid', 'done')`, and `paid` is not among the listed values because
  no row holds it today. For now the author adds it to the column's `values`, which `--merge` keeps, and the check (§4) shows where that is needed.
  `column_facts.md` §2.3 plans the real fix, in the compiler.

**Later.** `column_facts.md` §3 has `measure` entries with the same names, `says` and `also_called`, which programs can call. Their expansion is a
fragment on a table, so a definition that becomes a measure needs its query rewritten. The sentence and the words carry over. The
`value_notes` planned there for the meaning of each value stays useful. Until then a `description` says it in words.

## 3. What the model sees

`pipette describe` puts each description under what it describes, and the definitions after the tables:

```
About this database
  Tamarack Trail Supply sells camping gear to shops in the US and Canada, online, and in one showroom.
  ...
  Times are read in America/Los_Angeles, the company's time zone. Do not convert them.

table account_move  (key: id)
  -- One row per invoice, bill, credit note or journal entry.
  state text  values: 'cancel', 'draft', 'posted'
    -- Only 'posted' counts.
  ...

Definitions (write the query out; these are not functions or tables)
  invoiced_sales: customer invoices less credit notes, before tax, by invoice date
    account_move | filter state = 'posted' and move_type in ('out_invoice', 'out_refund') | group : v = sum(amount_untaxed_signed)
  ...
  "revenue" can mean booked_sales, invoiced_sales or net_revenue. Pick by the question's words, and say which one you used.
```

- **`--lang sql`** (*new* for `describe`) prints the tables as SQL declarations, and the `sql` text of each definition in place of the `pipette` one. A
  definition without a query in the language asked for shows only its `says`.
- **The time zone line is made from the declaration,** and differs by language. In SQL nothing converts by itself, so there it gives the expression to
  write: `(create_date at time zone 'UTC' at time zone 'America/Los_Angeles')::date`. Written by hand in `about`, "stored in UTC" would lead a
  Pipette program to convert a second time, and be silently wrong. As built, the SQL expression names the business's zone itself, so it
  gives the right day in any session. The line also says what to do with a `timestamp with time zone` and with an unmarked timestamp, and
  that elapsed time, and comparing two kinds of time, need moments: a difference of two clock times is an hour off when the clocks changed in between.
- **The last line is made from `also_called`,** for each word that two or more definitions share. As built, a definition also shows its own
  `also_called` words, since one that nothing else shares would not be seen otherwise.
- **Everything is shown.** The pilot's text added about 7,800 prompt tokens for the larger database and 3,900 for the smaller one (Qwen4's count). It
  is the same for every question, so it can be cached. Choosing the relevant part per question would be cheaper, but a
  definition that is left out fails silently, so that waits until some catalog is too big to show.
- **Using a definition's name gets a useful error,** with its query to write out, or its `says` if it has none in that language. Today:

  | Written | Result |
  |---|---|
  | `account_move \| group : v = invoiced_sales()` | `unknown_function` |
  | `invoiced_sales \| take any 1` | `unknown_table` |
  | `invoiced_sales()` | a syntax error |
  | the same in SQL | nothing at compile time; the server refuses it |

  In SQL it stays so, since the checker does not know what else the server has: `run --lang sql` adds the meaning and the query to the server's refusal.

## 4. Keeping it true

A wrong definition is worse than none, since the model trusts it. `pipette catalog check <file>` (*new*, also planned in
`column_facts.md` §2.6) reports problems and questions.

**Problems** (exit status 1):

- a field name that is nearly a known one, such as `defintions`. Other unknown fields are left alone, since files may have their own;
- two definitions with one name, or a `{D}` with no value in `params`;
- a `pipette` query that does not compile;
- with `--conn`, a table or column in the file that the server does not have, or has with another type. `--merge` notices this today, but only
  prints a line and exits with 0;
- with `--conn`, a definition that cannot run: the server refuses it, or for a `pipette` query a data check stops it;
- with `--conn`, a definition whose two queries disagree for any of the `params`;
- a query that ran out of time. It is reported as *not checked*, and an unfinished check must not look clean.

**Questions for the author** (exit status 0):

- a `timestamp without time zone` with no `stored_in`;
- a `table.column` in a description or in `about` that does not exist. A question, because prose also contains file names and expressions;
- a column with a short list of values, on a table that a definition uses, with no description;
- with `--conn`, a definition whose result is empty, null or zero, and tables or columns the server has and the file does not, for tables in the file.

**How it runs them.** Read-only, one at a time, each with a time limit. An `sql` query runs as written, without Pipette's null checks: those stop the
correct `paying_customers` above, because 15 rows have no date. Without `--conn` an `sql` query is not checked at all, since the SQL
checker does not look for unknown tables or columns. *Agree* means the same rows in any order, columns compared by position, and numbers to six
significant digits. Results above 10,000 rows count as not checked.

The check cannot see whether a definition is *right*, only whether it runs and agrees with itself. Two queries that agree on two dates can differ on a third. Being right
stays with the person who approves it.

**Writing the first version.** A blank page is the real cost here. A short one covers the time zone, the fiscal year, which status values
count, the currency of each amount, and the five figures people ask for most. A model can draft it from the schema, and the
questions above show what is missing, but a person has to approve every line.

**Large schemas.** Odoo's database has 574 tables, and the pilot showed 40 of them with 307 of their 1,320 columns. `pipette catalog --tables a,b,c` (*new*)
writes only those tables. It leaves out foreign keys to other tables (91 of 439 here) and lists them on stderr, because a file with a key to a missing
table does not load. Columns are then deleted by hand. `--merge` does not add them back. It does write every object's fields in alphabetical order today, so the first
merge of a hand-written file changes nearly every line. It should keep the order.

**Trust.** This text goes into the model's prompt, and its queries run in the check. So it comes only from a file that a person keeps, never from
the live database. We do not import PostgreSQL's table and column comments: anyone who owns a table can write them, and the 16 we looked at in Odoo's
database are labels ("Status", "Order Date").

## 5. The time zone

Two of the 14 definitions failed in Pipette, both for the day in the company's time zone. One column is a `timestamp` stored in UTC, the other a `timestamp
with time zone`. There is no direct way to write it:

| Written as | Result |
|---|---|
| `cast((date_order at time zone 'UTC' at time zone 'America/Los_Angeles') as date)` | syntax error |
| `timezone('America/Los_Angeles', timezone('UTC', date_order))` | `unknown_function` |
| `cast(date_order - interval '8 hours' as date)` | runs, and is wrong in summer time |

There are ways around it, and we checked that they give the right numbers. Each asks the model for arithmetic it can get silently wrong:

- a filter with its edges worked out in UTC (`>= timestamp '2026-03-01 08:00:00'` and `< timestamp '2026-04-01 07:00:00'` for March);
- a `case` that takes off 8 or 7 hours depending on the date;
- for a `timestamp with time zone`, setting the zone on the connection, which the program does not control.

TM-3 is the agreed fix: one `time_zone` per catalog, and `stored_in` on columns kept in another zone. **We propose to build it first,** because it adds something the
language cannot say, where the other rules are checks. It is declared once, and every program then gets the right day without the model doing anything.

The rest of `column_facts.md` and `time.md` (B-1, B-2, U-1, S-1, A-1, TM-2, TM-4, TM-5) stays as designed and is not built. The reason to come back
to it would be a database whose definitions are missing or old, or a model that ignores them.

## 6. How we will know it works

| Test | Compared | What follows |
|---|---|---|
| **T0** Is the page of definitions enough without the long description? | SQL with the page alone, against both (done) | how much people are told to write |
| **T1** Is the catalog form as good as the page? | SQL with `describe --lang sql`, same content, against both | if it is worse, `describe` prints all the text in one block after the tables, and we test again |
| **T2** Do definitions help in Pipette? | Pipette with and without the text. Both have TM-3 and its line | a first look, no threshold |

**Done, 24 and 25 December 2026** (`eval/pilot/RESULTS.md`). **T1:** the catalog form is not worse by the rule, for either model, and stays. A small loss for Qwen4 is not
ruled out. **T2:** the text takes Qwen4 in Pipette from about 27% right to 67%, and from 58% silently wrong to 30%. SQL with the same text gets 73% and 27%.

- All 158 questions, two runs each, Qwen4-35B with thinking on. T1 also with Sonnet.
- **T1 can only catch a large loss.** Qwen4's two runs of one arm differ on 23 questions, so the difference between two averages has a standard error of
  about 3.4 questions, and for Sonnet about 1.7. *Worse* therefore means more than 7 more silently wrong answers for Qwen4, or more than 4 for Sonnet. Below that,
  we read every question that got worse in both runs and look for text that was lost or misplaced.
- **These questions have been read closely.** `RESULTS.md` says a changed page needs new ones. T0 and T1 only remove or move text, and nobody may reword it: a script
  or someone who has not seen the questions moves it. T2 is a direction and not a result. Any claim about how much definitions
  help needs a database and questions we have not worked on.

## 7. Order of work

| Step | What |
|---|---|
| T0 | needs no code, and can run at any time |
| D1 | TM-3: `time_zone`, `stored_in`, `date_in`. Built |
| D2 | `about`, `description` and `definitions` in the file; `describe` in both languages; the errors of §3. Built |
| T1, T2 | with both pilot databases moved into catalog files |
| D3 | `catalog check`, `catalog --tables`, `--merge` that keeps the order of fields |

## 8. Decisions

**Decided 23 December 2026:** all five as picked below. Work starts with TM-3.

1. **Wait with the other rules, although the threshold was reached?** Pick: yes, for the reasons in §1.
2. **Build TM-3 now?** Pick: yes, first (§5). Without it, definitions help SQL users more than Pipette users.
3. **In the catalog's JSON, or in a Markdown page beside it?** Pick: JSON. Long text is unpleasant to write there, which is why `about` is a list of
   short paragraphs. A page is nicer to write, but much less of it can be checked, and it repeats table names that the catalog has already.
4. **One language per definition, or both allowed?** Pick: both allowed, and the check compares them.
5. **Enforce anything besides the time zone?** Pick: no. The model may ignore a description, and the answer will not say so.

**Added after the decisions:** in the pilot's records, asking the model twice and holding back an answer when the two disagree would have
cut Qwen4's (thinking on) silent errors on the main set from 26% to 10%, at the cost of about one right answer in ten. It found almost nothing
for Sonnet without definitions, whose errors repeat. This was measured after the results were known, so it gets its own design note and a
test with the threshold set in advance (`ask_twice.md`). **Result, 24 December 2026:** it failed that test, and is not built.
