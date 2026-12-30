# Facts about a database, shown when a query needs them: draft rules and test plan

**Status:** **stopped after step 2** (30 December 2026, §5), as agreed beforehand. Nothing was run on the model.

**In short.** After the second look, 22 of the 37 real errors on last night's new questions had to do with how the company's database works: a fact not known or not used (12), till sales counted twice (6), a sign (4). We could state such facts as short rules.
Nine are drafted in §1 and checked in the data. **They should not be tested as they are:** they fit the questions they were written from and hardly touch the older practice questions (§2). §3 proposes a sheet of rules written
by someone who has not seen the errors, and two cheap checks before a night of runs.

## 1. Nine draft rules

Each is true in the practice database (checked by query on 30 December). "Shown when" is what the query reads.

| | Rule, as the model would see it | Shown when the query reads | Check |
|---|---|---|---|
| 1 | Till sales and returns are also stock moves, from and to `SHOW/Stock`. Quantities taken from stock moves already include them: do not add `pos_order_line`. | till orders and stock moves | equal for all 34 products, 8,940 units |
| 2 | Goods between the distribution center and the showroom go by way of `Inter-warehouse transit`: one move out, another in. No move goes straight from one to the other. | moves between own locations, without the transit location | 294 moves in, 294 out, none direct |
| 3 | An order, an invoice or a delivery can name a contact person. The customer company is `res_partner.commercial_partner_id`. | orders, invoices or deliveries with `res_partner`, without `commercial_partner_id` | 236 of 1,822 orders, 333 of 2,197 invoices |
| 4 | `qty_delivered` is less returns, so ordered less delivered counts returned goods as well. Still to be shipped are the moves to a customer that are neither done nor cancelled. | `qty_delivered` | of 288 order lines with a gap, 222 have nothing left to ship |
| 5 | Reserved goods are set aside, not shipped: they are still on the shelf, and still owed to the customer. | `reserved_quantity` | 1,398 of 8,068 units in stock are reserved |
| 6 | `_signed` amounts are negative for supplier bills, customer credit notes and payments made. For a positive figure turn the sign once. | a `_signed` amount and one of these documents | no exception |
| 7 | The cost of the goods on an invoice is booked on two lines that cancel out, one on a cost account and one on inventory: take the cost account only. Purchase price variance is a cost account of its own, 509000. | cost lines by product | 4,447 pairs, each type of document sums to 0 |
| 8 | Exchange differences (journal `EXCH`) are matched against invoices and bills like payments. They are not payments. | `account_partial_reconcile` with a date | 105 matches |
| 9 | Of the 13 suppliers with bills, 6 sell goods: those with purchase orders. The others are the landlord, power, telephone, freight, software, accountants and an agency. | supplier bills or payments, without `purchase_order` | 6 and 7 |

## 2. Why not test these

**They were written after reading the errors,** so what matters is how many errors they reach elsewhere. `facts_reach.py` counts that on saved answers without the model. Answers after the second look, SQL and Pipette together:

| Questions | Real errors | In an answer that would be shown a rule |
|---|---|---|
| Last night's 77, which the rules were written from | 37 | 25 |
| The 119 older practice questions on this database, two runs | 59 | 6 |

An upper limit: a rule can be shown and not be about the mistake. If new questions are like the older ones, nine perfect rules would mend at most one real error in ten. The marked choices went the same way: 19 to 2 on the questions they were chosen
from, no clear gain on new ones (FRESH.md).

**A longer page was tried on 28 December** (WORDS.md, branch `eval/facts-pilot-data`): six rules put after the definitions. Labels improved, but answers wrong in content went from 25 to 26 of 104: 14 were mended and 13 others went wrong. The model also applied rules
where they did not belong. So a rule should reach the model only when its query reads the tables concerned, and only in the second look, where the note spoiled no answer that was right at first.

## 3. Proposal: a sheet written without knowing the errors

Such facts are many and each is rare. A sheet has to be broad to help, and showing only the rules a query needs is what makes a long one bearable. This also tests what a company would do: write down what is known about its database, without knowing its
model's mistakes.

| Step | What | Where, how long | Go on if |
|---|---|---|---|
| 1. Write | A blind session (Sonnet) gets the tables, the description, the definitions and read-only access. It writes up to 40 rules of one or two sentences: where would a careful analyst new to this database go wrong? Each has the columns that call for it and a query that proves it. A second session checks every rule. Neither sees our questions, results or the nine rules above | here, about half an hour | |
| 2. Count | For the 96 real errors of §2: which would be shown a rule, and does that rule name the mistake? A reader decides the second part without knowing which sheet a rule is from; the nine rules above are mixed in as a yardstick and counted apart. Also: how many right answers would be shown one, and how many rules at once | here, about an hour | a **blind** rule names the mistake in at least 24 of the 96, at least 10 of them among the 59 of the older questions |
| 2b. Merge | The nine rules join the blind ones: duplicates out, the clearer wording kept, each rule marked `blind`, `ours` or `both`. Steps 3 and 4 use the merged sheet | here | |
| 3. Try | Second look with rules on the saved answers of the practice questions, only where a rule is shown, at most five rules at a time. Wording may still be changed after this | the model server, 2 to 3 hours | no more than 1 in 20 good answers spoiled |
| 4. Test | The sheet is locked. Then blind sessions write 100 new questions as in FRESH.md, with last night's questions to avoid. One run in each language: first answer, second look with the note as the tool has it now, and the same look with the rules added | the model server, 9 to 10 hours | |

**Rule for step 4,** on the answers that are shown a rule, both languages together (real error: wrong in content, or no answer):

| Word | When |
|---|---|
| does harm | more than 1 in 20 of the answers that were good without the rules (at least 2) become real errors |
| second run needed | fewer than 8 real errors among these answers after one run |
| helps on new questions | real errors fall by a third or more, and p < 0.05 |
| no clear gain | anything else |

With 100 questions, and if a rule is shown for 40% of the answers and a third of those are real errors, the test finds a gain with a probability of about 0.8 when the rules mend half of the errors, and 0.35 when they mend a third. If fewer errors are among them, it finds less: step 2 is there to
see that beforehand.

**What it would not show.** That blind rules alone are enough: the sheet of step 4 is a merged one. That is fair to new questions, whose writers see no rule, and it is what a company would do: write down what it knows, then add a rule when it finds a mistake. We report which mark the rules shown for each mended answer had, but expect too few of each to prove much. One company, whose data is invented, and one model.

**If step 4 passes,** the catalog gets a list of `facts` beside `choices`: what it says, and the columns that call for it. That needs its own design note.

## 4. Decisions

Agreed on 30 December 2026:

1. The sheet is written blind (§3); the nine rules are not tested alone.
2. The blind rules decide step 2 by themselves. After that the nine join them (step 2b).
3. The blind sessions of steps 1 and 4 use Sonnet through the user's Claude account.
4. Stop after step 2 if the blind sheet reaches too few errors.

## 5. Result: stopped after step 2

**Step 1.** A blind Sonnet session wrote 33 rules in 5 minutes, each with a proof query. A second one, also blind, checked them: 12 kept as they were, 21 changed (some only in when they are shown), none dropped. Without having seen an error, the sheet has the facts of five of our nine rules (transit, contact
persons, still to ship, reserved, exchange differences).

**Step 2.** Other readers first wrote down what is wrong in each of the 96 answers, before seeing a rule. Then two readers, each alone, matched mistakes and rules, with both sheets mixed and no marks. They agreed on all 96 about whether any rule names the mistake, and nearly always on which.

| Real errors where a rule | Blind sheet (33) | Our nine |
|---|---|---|
| names the mistake: last night's 37 | 13 and 16 (reader A, B) | 22 |
| names the mistake: the older 59 | 20 | 6 |
| names it **and would be shown**: all 96 | **5** (24 needed) | 15 |
| of these, among the older 59 | **3** (10 needed) | 1 |

Both marks are missed, so the plan stops here.

**Why.** Two things, counted after the result was known:

- *The rules know the mistakes, the triggers do not find them.* The writer had to guess the wording of a wrong query. Often the query lacks the very table the rule is about, because leaving it out is the mistake. Part of it was our matching: a Pipette program often
  does not spell out table names. Matched on the SQL it compiles to, the count is 14 of 96 and 9 of the 59, still under both marks.
- *Showing all 33 rules every time would not save it.* The older answers were made before the `choices` note existed. With the note, 28 of the 59 are already mended, most of them the ones the blind sheet names. Of the 68 errors left, it names 19 to 22, and
  only 6 of the 31 older ones. That is the ceiling, if the model followed every rule.

**What the rest is.** About half of the 68 are named by no rule of either sheet: a sum over too many cost accounts, a discount worked out instead of taken from the booked amount, sorting by a rounded number, a missing link between two tables, a day in the wrong time zone.

**What stays.** A model can write such a sheet blind, quickly and correctly. It may still serve people who write definitions; as a way to make this model's answers right it reaches too little.
