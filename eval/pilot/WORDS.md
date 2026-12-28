# Words and names in the definitions: settings and rule

Written on 28 December 2026, before the run.

**Why.** Eleven practice questions are answered wrong in both runs in SQL and in Pipette. Reading them, and the other SQL answers still wrong
after the second look, shows facts the company knows and its page of definitions does not state:

- "goods" leaves services out. Only the description of `product_template.type` hints at it;
- which name to show: the model prints `Goods / Hydration` (`complete_name`) where the reference has "Hydration", or a product's code;
- "Cost of Goods Sold" is one account, and the model takes all accounts of its type;
- transfers between the two locations go by way of a transit location, so a search for direct moves finds nothing.

**What is tested.** [definitions/odoo_words.md](definitions/odoo_words.md), 14 lines put after the definitions page. Nothing else changes: arm S1,
Qwen4-35B with thinking on, temperature 0, two runs, no checks and no second look, compared with the two runs of 23 December.

**Questions.** 52 of the practice set, picked by `words_test.py` from the reference queries and the questions' words, not from results. A question can be
in more than one of the first four groups.

| Group | Questions | Before, two runs: right | wrong in content | wrong only in text or order |
|---|---|---|---|---|
| goods | 15 | 18 | 11 | 1 |
| category names | 12 | 2 | 7 | 15 |
| account names | 5 | 8 | 2 | 0 |
| transfers | 1 | 0 | 2 | 0 |
| controls: other questions about products, or "goods" in another sense | 22 | 33 | 7 | 4 |

**Rule.** The page works if all three hold over both runs:

1. goods: at most 5 answers wrong in content (11 before);
2. category names: at most 7 answers wrong only in text or order (15 before);
3. controls: at least 31 right (33 before).

Failed answers count as not right. The other two groups hold one affected question each: reported, not judged.

**What it cannot show.** The page was written after reading these mistakes, so this tests whether the model follows such a page and whether the page does
harm, not how much a company gains that writes one without knowing its model's mistakes.

## Result (28 December 2026)

**The rule is not met.** Naming holds, goods and controls do not. No query failed. The page, the prompts and the questions were not changed between this rule and the end of the runs.

| Group | Answers | Right | Wrong in content | Wrong only in text or order | Rule |
|---|---|---|---|---|---|
| goods | 30 | 18 → 22 | 11 → 8 | 1 → 0 | at most 5 in content: **no** |
| category names | 24 | 2 → 19 | 7 → 5 | 15 → 0 | at most 7 in text: **yes** |
| controls | 44 | 33 → 30 | 7 → 10 | 4 → 4 | at least 31 right: **no**, by one |
| account names | 10 | 8 → 6 | 2 → 4 | 0 | reported only |
| transfers | 2 | 0 → 2 | 2 → 0 | 0 | reported only |
| all 52 questions | 104 | 60 → 74 | 25 → 26 | 19 → 4 | |

17 questions come out better, 9 worse (sign test p = 0.17). **Nearly all of the gain is in labels; about as many answers are wrong in content as before:** paired by run,
14 went from wrong in content to right and 13 from right to wrong in content. Read by hand, one "label" before and one after has a wrong month (inventory-20).

**The model follows the page.** Queries on goods that do nothing about services: 16 of 30 before, 2 after (sales-18, both runs). Answers that print a category
with its parent: 17 of 24 before, none after. Transfers were looked for in the right place both times.

**Why goods still misses its limit.** One of the 8 answers left lists services (sales-18). The others are about something else: a difference taken between rounded
prices, off by a cent (sales-15, twice); a top 10 ordered by the rounded ratio, which lets the wrong product in (sales-39, twice, as before); a sign
(sales-11); three rows where one was asked for (sales-14); and time-09, wrong once before for another
reason, now a side effect of the page (below). So "goods" explained less of these errors than the plan assumed.

**Side effects of the wording.** Read afterwards, so these are explanations and not measurements:

- time-09, wrong once: "What did shops order after a Store Display Setup? Goods only." The setup is itself a service. The model put the condition on it too,
  and found nothing.
- time-18, wrong twice, right twice before: asked about "Hand Warmers", the model now looks for a product of exactly that name, where it used `ilike` before. The
  product is "Hand Warmers Pair". The line on showing `name->>'en_US'` stands under "Names to show", and was taken as a rule for searching too.
- time-21, wrong once: "a Freight Charge" is a product; the model looked for an account of that name. The line on account names invites it.
- That line fixed one answer of two on "Cost of Goods Sold" and cost the one in time-21. That is too little to keep it.
- sales-36, one of two wrong before and after: the wrong answer now selects growing shops (`commercial_partner_id`) where the question says states. The line on companies may
  have invited that.
- The other new mistakes have no visible link to the page: a sign (accounting-25 twice, sales-31), a cent lost in converting currency (sales-31), interest looked for under
  one account type only (accounting-10), cost lines that cancel out (sales-30), deliveries of both locations counted (inventory-25). Two runs with another prompt differ in
  such places anyway.

**What follows.** Keep the lines on goods, transfers and category names; say of goods that the condition is for the products asked about. Drop the one on account names. Say of names that they are for the result only, and that a
search should also find longer names. That version is not tested.
