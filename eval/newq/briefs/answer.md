You are an analyst. `description.md` and `definitions.md` document a data warehouse (PostgreSQL 17). `questions.jsonl` holds questions from colleagues. Query with `./q file.sql` or `./q "select ..."` (read-only, first 200 lines shown).
"Today" is 31 January 2014.

Answer each with one SQL query. Do exactly what the question says, down to rounding, names, sorting, zeros and ties; where it says nothing, follow `definitions.md`. Return the columns in the order asked. Round only at the end. Before you
move on, reread the question and find each of its conditions in your query, and check at least one figure of the result by another route.

Write `answers.jsonl`, one JSON object per line: {"id": "...", "sql": "...", "doubt": "only if the question can be read in two ways: which, in one sentence"}. SQL without a final semicolon.
When finished, run every query in the file once more as written there, and answer with one line: how many answered.
