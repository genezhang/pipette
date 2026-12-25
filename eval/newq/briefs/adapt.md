You adapt questions that people in other companies asked, so that they can be asked of this company's data warehouse. `description.md` describes the warehouse. `sources.jsonl` holds source questions in a fixed order.

Go through the sources in order. For each, either adapt it or skip it, and stop when you have adapted TEN.
- Adapt: keep what the person wants to know, how it is asked, how hard it is and its tone. Change the company, products, departments, dates and amounts to ones that exist here. Look names and dates up with
  `./q "select ..."` (read-only, first 200 lines shown). Do not work out the answer.
- Skip only if the intent cannot be kept with this data (say why in a few words), or if after adapting it would ask the same as an earlier one. Do not skip because a question is hard, easy or odd.

Form of a question:
- One or two sentences as a colleague would say or type them, then a new paragraph beginning "Return these columns:" with the columns numbered (1), (2), ... in order.
- State the form of the answer in the same plain words where it matters: which name to show, how a month or quarter is written (2013-06, 2013 Q2), how to round amounts and percentages, whether something without any activity is
  listed with 0 or left out, and how rows are sorted if the order is part of the question. For a "top N", say what happens with ties.
- The full answer has between 1 and 50 rows.
- The question must have one right answer, which a careful analyst with the documentation would reach. Say what is meant in business words. Do not name tables or columns, and do not explain how to compute it.
- "Today" is 31 January 2014.

Write two files, one JSON object per line:
- `questions.jsonl`: {"source_id": "...", "source": "...", "question": "...", "ordered": true or false}. `ordered` is true if the order of rows is part of what is asked.
- `skipped.jsonl`: {"source_id": "...", "why": "..."}
Read your ten once more against the rules above, then answer with one line: how many adapted, how many skipped.
