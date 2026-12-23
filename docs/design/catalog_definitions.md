# Definitions in the catalog

**Status:** proposal, for review (23 December 2026). Nothing here is implemented.

**In short.** A catalog file can hold what a database means as well as what it contains: a few paragraphs about the business,
notes on tables and columns, and named definitions such as `invoiced_sales`. `pipette describe` shows them to the model, and
`pipette catalog check` finds the ones that no longer fit the database. The compiler enforces none of it. It is the small step
that the pilot supports, and it comes before the rules of `column_facts.md`, which it does not support so far.

One thing has to come with it. Pipette cannot convert time zones, so a Pipette program cannot follow the most
useful line in the pilot's definitions (§5).

## 1. Why

**The pilot** (`eval/pilot/RESULTS.md`, on the branch `eval/facts-pilot-data`): 158 questions on two databases, in plain SQL.
Silently wrong answers on the 59 main questions, first and second run:

| Model | Tables and columns only | With a description and a page of definitions |
|---|---|---|
| Sonnet 5.6 | 20, 19 | 3, 2 |
| Qwen4-35B, thinking off | 55, 53 | 38, 38 |
| Qwen4-35B, thinking on | not run | 15, 16 |

- **Writing it down was by far the largest effect in the pilot,** and it needed no new language.
- **Little was left for the planned rules.** With thinking on, none of Qwen4's main-set answers with wrong numbers came from currency, units,
  time zones or fiscal dates. Of all 158 questions, at most 1 and 3 did. (One reader, after seeing the results.)
- **One missing fact did most of the damage.** Without the page, about 39 of Sonnet's 49 answers with wrong numbers came from not knowing that times
  are stored in UTC.

**What the pilot does not tell us:**

- *Which part helped.* The model got a description of the company (21 and 8 KB) and a page of definitions (7 and 6 KB) together.
- *Whether it helps in Pipette.* Only SQL was tested.
- *Whether an ordinary page is enough.* Ours was written for the database, and it was tidy and complete.

**Why the catalog, and not a page beside it.** A page works, and nobody has to wait for this note to write one. In the
catalog each note sits next to its column, so a check can tell when the column is gone. The definitions run, so a check can tell
when one stops working. There is one file to review and version, and `pipette catalog --merge` already keeps
fields it does not know (tested with the fields below).

## 2. What goes in the file

```json
{
  "about": [
    "Tamarack Trail Supply sells camping gear to shops in the US and Canada, online, and in one showroom.",
    "The fiscal year runs from 1 May to 30 April and is named after the year it ends in.",
    "Timestamps are stored in UTC. The company's days are Pacific days."
  ],
  "tables": [
    {"name": "account_move",
     "note": "One row per invoice, bill, credit note or journal entry.",
     "columns": [
       {"name": "state", "type": "text", "note": "Only 'posted' counts."},
       {"name": "amount_untaxed", "type": "numeric",
        "note": "In the document's currency, and positive on credit notes too. For dollars with a sign use `amount_untaxed_signed`."}]}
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
     "params": {"D": "date '2026-04-30'"}}
  ]
}
```

(The last definition belongs to the pilot's other database. It is here to show `params`.)

| Field | On | Meaning |
|---|---|---|
| `about` | the catalog | short paragraphs about the business: what it does, fiscal year, currency, time zone, what "today" is |
| `note` | a table, a column | what a reader has to know: which rows count, the currency or unit, the date to use, which name to show |
| `definitions` | the catalog | a list, each with a `name` and a `says` |
| `says` | a definition | the meaning in one sentence. Required, and enough on its own |
| `also_called` | a definition | words people use for it, shared with others if that is how people talk |
| `pipette`, `sql` | a definition | a whole query that computes it over all time, or on the date in `params`. Either, both or neither |
| `params` | a definition | example values for `{D}` and the like, used only by the check |

- **All of it is optional,** and a catalog with none of it works, and prints, exactly as today.
- **A definition is a whole query,** not a fragment such as `sum(amount) from invoice where ...`. That is what makes it checkable. The model
  adapts it: adds a date range, a group, a join.
- **Two languages, because one does not serve the other.** We wrote 14 of the pilot's definitions in Pipette and ran them beside the
  SQL. Twelve gave the same result. But at least four of those were refused until a condition was added that SQL does not need
  (`account.account_type is not null`), and the SQL that Pipette generates is not something to learn from. Someone who uses only one language writes only that one.
- **Notes say which values count.** One correct definition was refused: showroom sales count `state in ('paid', 'done')`, and `paid` is
  not among the listed values because no row holds it today. The fix is to add it to the column's `values`, which `--merge`
  keeps. The check (§4) runs into this first, so a model does not have to.

These are the same names, `says` and `also_called` as in `column_facts.md` §3. If a definition later becomes a `measure` that programs can call, it
gains an expansion and keeps the rest.

## 3. What the model sees

`pipette describe` puts each note under what it describes, and the definitions after the tables:

```
About this database
  Tamarack Trail Supply sells camping gear to shops in the US and Canada, online, and in one showroom.
  ...

table account_move  (key: id)
  -- One row per invoice, bill, credit note or journal entry.
  state text  values: 'cancel', 'draft', 'posted'
    -- Only 'posted' counts.
  ...

Definitions (write the query out; these are not functions)
  invoiced_sales: customer invoices less credit notes, before tax, by invoice date
    account_move | filter state = 'posted' and move_type in ('out_invoice', 'out_refund') | group : v = sum(amount_untaxed_signed)
  ...
  "revenue" can mean booked_sales, invoiced_sales or net_revenue. Pick by the question's words, and say which one you used.
```

- **`--lang sql`** (*new* for `describe`) prints the tables as SQL declarations, and the `sql` text of each definition in place of the `pipette` one. A
  definition without a query in the language asked for shows only its `says`.
- **The last line is made from `also_called`,** for each word that two or more definitions share.
- **Everything is shown.** The pilot's text added about 7,800 prompt tokens for the larger database and 3,900 for the smaller one (Qwen4's count). It
  is the same for every question, so it can be cached. Choosing the relevant part per question would be cheaper, but a
  definition that is left out fails silently, so that waits until some catalog is too big to show.
- **A call to a definition gets a useful error.** Models will try `invoiced_sales()`. Today that is `unknown_function`. The message will
  give the definition's query to write out instead.

## 4. Keeping it true

A wrong definition is worse than none, since the model trusts it. `pipette catalog check <file>` (*new*, also planned in
`column_facts.md` §2.6) reports two kinds of finding.

**Problems** (exit status 1):

- a field the catalog does not know, such as `defintions`, which is ignored without a word today;
- a name in backticks, in a note or in `about`, that is no table, column or definition;
- two definitions with one name;
- a `pipette` query that does not compile, or an `sql` query that reads a table or column the catalog does not have;
- with `--conn`, a query that the server refuses or that a data check stops, and a definition whose two queries give different results.

**Questions for the author** (exit status 0):

- a `timestamp` stored without a time zone, when nothing says which zone it is in;
- a column with a short list of values, on a table that a definition uses, and no note on which of them count;
- with `--conn`, a definition whose result is empty, null or zero.

Queries run read-only, one at a time, each with a time limit; one that runs out of time is reported as not checked. The check cannot see whether a
definition is *right*, only whether it runs and agrees with itself. That stays with the person who approves it.

**Writing the first version.** A blank page is the real cost here. A short one covers the time zone, the fiscal year, which status values
count, the currency of each amount, and the five figures people ask for most. A model can draft it from the schema, and the
questions above show what is missing, but a person has to approve every line.

**Large schemas.** Odoo's database has 574 tables and the pilot showed 40. `pipette catalog --tables a,b,c` (*new*) writes only those.
`--merge` already refreshes only the tables in the file.

**Trust.** This text goes into the model's prompt, and its queries run in the check. So it comes only from a file that a person keeps, never from
the live database. We do not import PostgreSQL's table and column comments: anyone who owns a table can write them, and in Odoo's database
all of the ones we looked at are labels ("Status", "Order Date").

## 5. What Pipette lacks

Both definitions of the 14 that failed ask for the same thing, the day of a UTC timestamp in the company's time zone:

| Written as | Result |
|---|---|
| `cast((date_order at time zone 'UTC' at time zone 'America/Los_Angeles') as date)` | syntax error |
| `timezone('America/Los_Angeles', timezone('UTC', date_order))` | `unknown_function` |
| `cast(date_order - interval '8 hours' as date)` | runs, and is wrong for the part of the year on summer time |

A model that is told the zone and writes Pipette can therefore only fail or be silently wrong. The fix is already agreed: TM-3 of `time.md`, one time zone per
catalog and `stored_in` on the columns that need it. **It should be built with this step, not left with the other rules,** because it is a missing
feature and not a check:

- the declaration is made once, and every program then gets the right day without the model doing anything;
- `about` still says it in words, for SQL and for the reader. The check compares the two when both are there.

The rest of `column_facts.md` and `time.md` (B-1, B-2, U-1, S-1, A-1, TM-2, TM-4, TM-5) stays as designed and is not built. The reason to come back
to it would be a database where definitions are missing or old, or a model that ignores them.

## 6. How we will know it works

| Test | Compared | Go on when |
|---|---|---|
| **T0** Is the definitions page enough without the long description? | SQL with the page alone, against both (done) | no threshold: it tells us how much people have to write |
| **T1** Is the catalog form as good as the page? | SQL with `describe --lang sql`, same content, against the page | on average at most 5 more silently wrong answers of 158, for each model |
| **T2** Do definitions help in Pipette? | Pipette with and without them, after TM-3 | no threshold: a first look |

- Qwen4-35B with thinking on, all 158 questions, two runs each. T1 also with Sonnet.
- T0 needs no code.
- T1 may use the pilot's questions again because it only moves text around. Two runs of the same arm already differ by 3 of 158 (38 and 41), so 5 is
  about the least we can see.
- We have read these questions closely. So T2 is a direction and not a result, and any claim about how much definitions help needs a
  database and questions we have not worked on.

## 7. Order of work

| Step | What |
|---|---|
| D1 | `about`, `note` and `definitions` in the file; `describe` in both languages; the message for a called definition |
| D2 | `catalog check`, `catalog --tables` |
| D3 | TM-3: `time_zone`, `stored_in`, `date_in` |
| D4 | Both pilot databases moved into catalog files, then T1 and T2 |

D3 depends on nothing else and may come first. T0 can run at any time.

## 8. Decisions to make

1. **In the catalog's JSON, or in a Markdown page beside it?** Pick: JSON. Long text is unpleasant to write in JSON, which is why `about` is a list of
   short paragraphs. The page is nicer to write, but nothing in it can be checked, and it repeats table names that the catalog has already.
2. **One language per definition, or both allowed?** Pick: both allowed, and the check compares them.
3. **Build TM-3 now?** Pick: yes (§5). Without it, definitions help SQL users more than Pipette users.
4. **Enforce anything?** Pick: no. The model may ignore a note, and the answer will not say so. The pilot does not justify more yet.
