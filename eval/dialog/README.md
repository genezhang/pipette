# The dialog pilot

Plan: `docs/design/dialog.md`. The dialogs, reference answers and runs are not in the repository.

| Step | File |
|---|---|
| Draw the practice questions and write the prompts | `draw.py`, `rules.md` |
| Sessions without tools take them apart; others check | `blind.sh`, `check_prep.py` |
| Two sessions answer every step with SQL; compare them, and the last steps with the known answers | `answer.sh`, `q`, `compare.py` |
| Assemble the dialogs | `build.py`, `score_ask.py`, `spare.py` |
| Ask the model | `run.py`, `test_run.py`, `../prompts/dialog.md` |
| Score | `score_dialogs.py`, `perturb.py` (deliberately wrong answers) |

**Changes after drafting, before any run.** One `end` dialog was replaced and one `change` step got another number, because the lifted condition or the correction changed no row and
could not have shown a mistake. The columns an earlier step needs (`score_ask.py`) were fixed by hand from its words.
