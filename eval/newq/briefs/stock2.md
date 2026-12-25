You write questions about stock that {ROLE} of this company would really ask of its data warehouse in the course of a month. `description.md` describes the warehouse. Look names and dates up with `./q "select ..."` (read-only, first 200 lines shown). Do not work out the answers.

Write TEN. Vary the period, the level (product, category, whole company) and the subject. Most should need real work: about two middling and eight hard ones, with several conditions, a comparison between periods, a figure
related to another one, or a development over time. They should still be things this person needs, not puzzles.

Form of a question:
- One or two sentences as a colleague would say or type them, then a new paragraph beginning "Return these columns:" with the columns numbered (1), (2), ... in order.
- State the form of the answer in the same plain words where it matters: which name to show, how a month or quarter is written (2013-06, 2013 Q2), how to round amounts and percentages, whether something without any activity is
  listed with 0 or left out, and how rows are sorted if the order is part of the question. For a "top N", say what happens with ties.
- The full answer has between 1 and 50 rows.
- The question must have one right answer, which a careful analyst with the documentation would reach. Say what is meant in business words. Do not name tables or columns, and do not explain how to compute it.
- "Today" is 31 January 2014.

Write `questions.jsonl`, one JSON object per line: {"source_id": "written-1", "source": "written", "question": "...", "ordered": true or false}. `ordered` is true if the order of rows is part of what is asked.
Read your ten once more against the rules above, then answer with one line: how many written.
