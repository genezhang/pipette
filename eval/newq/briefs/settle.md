Two analysts answered the same questions about a data warehouse and got different results. `description.md` and `definitions.md` document it (PostgreSQL 17), `differ.jsonl` holds each question with the two queries, `a` and `b`, in no particular
order. Query with `./q file.sql` or `./q "select ..."` (read-only, first 200 lines shown). "Today" is 31 January 2014.

For each: find what makes the results differ, and decide from the words of the question, the two documents and the data which result is right. Both can be wrong. If a careful reader could defend both, the question is `open`. Do not decide by which
query looks better.

Write `settled.jsonl`, one JSON object per line: {"id": "...", "right": "a|b|neither|open", "why": "one or two sentences", "sql": "the right query, corrected if neither was; empty for open"}. SQL without a final semicolon.
When finished, run every `sql` once more as written there, and answer with one line: how many a, b, neither, open.
