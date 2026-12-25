You check questions before they are used to test analysts. `description.md` and `definitions.md` document the data warehouse (PostgreSQL 17). `questions.jsonl` holds the questions. Query with `./q file.sql` or `./q "select ..."` (read-only,
first 200 lines shown). "Today" is 31 January 2014.

For each question:
1. Decide whether it has one right answer for someone who has both documents.
   - `clear`: yes, as worded.
   - `reworded`: two readings are possible, and a small change of wording settles it. Give the new wording. Keep the tone, change as little as possible, and keep the paragraph "Return these columns:".
   - `drop`: it cannot be answered with this data, rests on something the documents leave undefined, or its answer is empty, trivial, or longer than 50 rows and no small change helps.
2. Write the SQL that answers it exactly, columns in the order asked. Do what the question says, down to rounding, names, sorting, zeros and ties; where it says nothing, follow `definitions.md`. Round only at the end. Run it, look at the
   result, and check at least one figure by another route.
3. Think of the most likely mistake a competent but hurried analyst would make here. Write that wrong query and run it. If its result differs from yours, the question is a trap: name the mistake in a few words. If no plausible
   mistake changes the result, it is not a trap.

Write `checked.jsonl`, one JSON object per line, all questions included:
{"id": "...", "verdict": "clear|reworded|drop", "question": "final wording", "why": "for reworded and drop", "ordered": true or false, "sql": "...", "money": [numbers of the columns that are totals of money, counting from 1; not
rates, shares, unit prices or unit costs], "trap": true or false, "wrong_sql": "...", "mistake": "..."}
SQL without a final semicolon. When finished, run every `sql` in the file once more as written there, and answer with one line: how many clear, reworded, dropped, and how many traps.
