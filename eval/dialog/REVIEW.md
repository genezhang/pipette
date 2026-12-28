# A second look after every step: settings and rule

Written on 27 December 2026, before the run. The user agreed to the test the same day; the settings and the rule are ours.

**Question.** In the pilot, 13 of the 16 mistakes in later steps came from the step before (`docs/design/dialog.md` §4). Does a second look after every step stop an early mistake from spreading?

**Setup.** The 40 dialogs of the pilot, SQL, Qwen4-35B with thinking on, the model's own history, the pilot's compiler, catalog and database. Two runs:

1. The pilot's run `own` is the version without a second look for run 1. Run 2 gets a new run of `own`.
2. `review` starts from that run's saved answers. After each answer the model gets it back with `prompts/dialog_review.md`: the tested list, with the words "the latest question, and the earlier ones as far as they still apply" and one sentence saying
   that an earlier query can be wrong too. The reply is read by the rules for hosts (`docs/design/coverage_step.md` §4): a line NO CHANGE wins over a query, a reply that was cut off changes nothing, and an empty answer does not replace a fuller one.
   The history then holds what the second look left. As long as it is the same as in `own`, the saved answer is taken. After a changed query, also one with the same rows, every later step gets a new answer, and those differ from run to run
   even at temperature 0. That is noise and favours neither version; steps with and without a saved answer are reported apart. Rejected attempts are not shown.
3. The user's three dialogs run once with the second look. They are read by hand and not counted.

**What counts as wrong.** One rule for all four files (`own` and `review`, two runs), the pilot's run included, so its numbers can differ a little from those in the note:

- An answer that `score_dialogs.py` calls right is right. One that failed is wrong.
- Every other one, those it calls `form` included, goes to two readers, who sort separately with the pilot's list of kinds. `form` and `reference` are not wrong, every other kind is. Where they disagree on that, it is wrong, and it is named.
- Where the second look changed an answer, the one before it (`first`) is judged in the same way.
- The same answer to the same step (query and rows) is sorted once. The answers are shuffled and carry no version.

**Rule.** The second look after every step is worth having if, over both runs together,

1. at least a third fewer steps are wrong,
2. at least 4 dialogs have fewer wrong steps and at most 1 has more, so that two dialogs alone cannot decide it, and
3. it turns at most 3 right answers wrong: right before the look, wrong after it, at the same step.

Also reported, without a rule: the sign test over dialogs, wrong final answers, mistakes taken over from the step before, new ones, and time and tokens per step.

**What it can show.** The mistakes lie in about 7 of 40 dialogs, so this shows only a large effect. The second run asks the same dialogs and mostly brings the same mistakes back; it says how steady the result is and is no independent evidence. The questions are
practice questions, and the prompt was changed for dialogs without a test of its own. If the rule is met, the next test is with new dialogs, kept closed.
