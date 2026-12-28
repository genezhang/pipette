# Taking finished questions apart into dialogs

People rarely ask a complicated question in one breath. They ask something simple, look at the answer, and go on from there. Below are finished questions from one company. Turn each
into the conversation that could have led to it. The person talks to an assistant that queries the company's database and shows a table after each step.

## For every dialog

- **3 to 5 steps**, each short and in the words a person in that job would use. No SQL and no table or column names.
- **Each step asks for one result** that can be computed and shown on its own. After it, the person has seen that table.
- **A step may lean on what came before** ("only the resellers", "the same for 2012", "those five"), as people do. It must still have one clear meaning at that point in the conversation.
- **No facts invented:** do not claim what an answer showed ("since March was so low").
- **The last step states the form of the final table**, using the finished question's own list of columns, rounding, order and handling of ties, where it has them. Earlier steps do not
  state a form.
- **`meaning`:** for every step, the complete question the person now wants answered, as one that stands on its own, with every condition that holds at that point and none that doesn't.
- **Dates:** write periods so that they are clear. Today's date is given with the company's page.

## The four kinds

Each question says which kind it needs.

- **`add`**: each step adds a condition, a comparison or a column to the result before it. All steps together say what the finished question says, no more and no less. The last step's
  `meaning` is the finished question.
- **`parts`**: the person works out separate results first and puts them together afterwards. At least two steps each produce a part that doesn't build on the other; a later step combines
  them ("now put the two side by side", "what is the difference?"). A part may be "the same for ..." with one thing changed. All steps together say what the finished question
  says, no more and no less. The last step's `meaning` is the finished question.
- **`end`**: like `add`, but one step in the middle or at the end lifts an earlier condition ("and for the whole company?"), so that it no longer holds from then on. The final question is
  therefore not the finished one, but as close to it as possible.
- **`change`**: like `add`, but a late step corrects something from an early one ("sorry, I meant by invoice date; same thing again"), and everything after the early step is to be
  redone with it. The final question is therefore not the finished one, but as close to it as possible.

## Marks

For every step, `chances` lists which of these apply. It may be empty.

- `carry`: an earlier condition must still hold although the step doesn't repeat it
- `lift`: an earlier condition must no longer hold
- `those`: the step speaks of the rows just seen ("those customers"), so they must be the same ones
- `change`: an earlier step is corrected and later ones must follow
- `grain`: the result is now per something else than before (from products to categories)

## If a question doesn't fit

If it can't be taken apart naturally in the kind asked for, or would need fewer than 3 steps, give `"skip": "<short reason>"` instead of `steps`. Don't force it.

## Answer

Only a JSON array, one object per question, in the order given:
`{"id": "...", "kind": "add", "steps": [{"say": "...", "meaning": "...", "chances": ["carry"]}, ...]}`
