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
