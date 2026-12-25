`pairs.jsonl` holds pairs of questions about the same data warehouse, each with an `id` and the texts `a` and `b`. For every pair decide whether they are the same question asked twice.

- `same`: whoever has written the query for one has the query for the other, but for a changed date, name or number, or an added or dropped output column.
- `different`: they need different logic, for example another measure, another comparison or another grouping.

Read every pair yourself; do not judge by a script. Write `verdicts.jsonl`, one line per pair: {"id": ..., "verdict": "same" or "different"}. End with one line that gives only the two counts, and nothing about any question.
