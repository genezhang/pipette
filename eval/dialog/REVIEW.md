# A second look after every step: settings and rule

Written on 27 December 2026, before the run. The user agreed to the test the same day; the settings and the rule are ours.

**Question.** In the pilot, 13 of the 16 mistakes in later steps came from the step before (`docs/design/dialog.md` §4). Does a second look after every step stop an early mistake from spreading?

**Setup.** The 40 dialogs of the pilot, SQL, Qwen4-35B with thinking on, the model's own history, the pilot's compiler, catalog and database. Two runs:

1. The pilot's run `own` is the version without a second look for run 1. Run 2 gets a new run of `own`.
2. `review` starts from that run's saved answers. After each answer the model gets it back with `prompts/dialog_review.md`: the tested list, with the words "the latest question, and the earlier ones as far as they still apply" and one sentence saying
   that an earlier query can be wrong too. The history then holds what the second look left. As long as the history is the same as in `own`, the saved answer is taken, so the two versions differ only by the second look. Rejected attempts are not shown.
3. The user's three dialogs run once with the second look. They are read by hand and not counted.

**What counts as wrong.** As in the pilot: `score_dialogs.py`, then two readers, separately, sort every answer it does not call right, those it calls `form` included. They do not learn which version an answer is from. Wrong if both say so; where they
disagree, the answer is named and counted as wrong.

**Rule.** The second look after every step is worth having if, over both runs (288 steps in each version),

- at least a third fewer steps are wrong, and
- it turns at most 3 right answers wrong (1%). Counted at the step itself: right before the look, wrong after it.

Also reported, without a rule: dialogs with fewer and with more wrong steps (sign test), wrong final answers, mistakes taken over from the step before, new ones, and time and tokens per step.

**What it can show.** The mistakes lie in about 7 of 40 dialogs, so this shows only a large effect. The questions are practice questions, and the prompt was changed for dialogs without a test of its own. If the rule is met, the next test is with new dialogs, kept closed.
