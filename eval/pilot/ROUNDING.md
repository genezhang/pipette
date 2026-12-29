# "Round only in the last stage", alone: settings and rule

Written on 28 December 2026, before the runs. In STATS.md this line was tested together with a list of functions; here it is the only difference.

- **Two arms, both fresh:** the current instructions (`prompts/pipette_now.md`) without and with the line (`prompts/pipette_round.md`). Same compiler (main, `2a23659`), same model and settings as in STATS.md.
- **Does it help?** `sales-15 -28 -34 -39`, six runs in each arm, 24 answers each. In the saved Pipette answers, every error known to come from early rounding is in three of these questions. None is known in the
  questions not used yet, so those cannot show a gain. This part measures whether the line works where rounding matters, not how often that is.
- **Does it hurt?** 40 of the 127 questions not used in STATS.md, one run in each arm: 20 drawn from the 56 where an earlier Pipette answer rounds before its last stage, 20 from the other 71 (seed 29).

**Rule:** the line goes into the instructions if it has at least 6 more right answers of 24 in the first part and at most 3 fewer right of 40 in the second. Right, wrong in content, labels only and failed are reported apart. No reruns of these questions if the rule is missed.
