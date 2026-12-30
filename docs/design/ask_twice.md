# Asking twice

**Status:** tested, and not built (decided 24 December 2026). The confirmatory test failed both of the marks set for it in
advance (§8): asking twice lowers the rate of silent errors among the answers shown by about a third, where 40% was needed. §1 to §5 are
the proposal from before the tests. Follows `catalog_definitions.md`.
**30 December 2026:** on the answers Pipette gets now, in SQL, on one database and at temperature 0, the same mark was met; `two_answers.md` has the figures and a new proposal.

## 1. Why

Rules catch mistakes that can be seen in a query: amounts repeated by a join, a day cut short, a null that
changes a count. With thinking on and a page of definitions, most of what Qwen4-35B still gets wrong is not of
that kind. It leaves out a condition the question states, takes the wrong sign, or starts a moving average
without its earlier rows. The query is valid and answers another question, so no rule can see it.

Such mistakes are often careless rather than consistent: asked again, the model does not make the same one.
So a second, independent answer can expose them. When the two answers differ, as a rule at least one is wrong,
and the answer is held back instead of shown. (Both can be right: a question with two readings, or one answer
that repeats a row the other has once.)

What the records we already have say. None of this needed new model calls, and none of it was planned before
the results were known (§5 says how it will be tested properly). The measure is §5's: of the answers shown,
how many are silently wrong, before and after holding back; and how many right answers are held back.

**Same model, same language, asked twice** (the facts pilot: 59 main questions, two runs, each used once as the
answer and once as the check; compared as in §3, with the pilot's scorer):

| | Silently wrong among answers shown | Ratio | Right answers held back |
|---|---|---|---|
| Qwen4-35B, thinking on, with definitions | 26% → **13%** | 0.51 | 10% |
| Qwen4-35B, thinking off, with definitions | 64% → 48% | 0.75 | 19% |
| Sonnet 5.6, with definitions | 4.2% → 1.8% | 0.42 | 3% |
| Sonnet 5.6, tables, columns, keys and short value lists only | 33% → 32% | 0.95 | 1% |

**Same model, Pipette and SQL** (earlier evaluation runs of Qwen4-35B, no definitions; one language's answer
shown when the other's agrees, or when the other failed, as §2 says; the records keep 50 rows, so two longer
answers agree when their row counts match and the kept rows agree):

| Set | Arms | Language shown | Silently wrong among answers shown | Ratio | Right held back |
|---|---|---|---|---|---|
| BIRD dev, 977 | untrained | Pipette / SQL | 32% → 21% / 30% → 22% | 0.65 / 0.74 | 12% / 14% |
| BIRD dev, 977 | trained | Pipette / SQL | 32% → 21% / 28% → 22% | 0.64 / 0.79 | 9% / 16% |
| LiveSQLBench dev, 208 | untrained | Pipette / SQL | 63% → 48% / 67% → 64% | 0.76 / 0.95 | 17% / 14% |
| LiveSQLBench dev, 208 | trained | Pipette / SQL | 65% → 41% / 75% → 59% | 0.62 / 0.79 | 32% / 16% |
| Clean suite, 122 | trained | Pipette / SQL | 11% → 0% / 1.6% → 0% | 0 / 0 | 5% / 13% |

Two blind readers judged 63 of BIRD Mini-Dev's 495 gold answers wrong. Mini-Dev is not among these 977, but
BIRD's gold answers are likely imperfect here too, so some of what is counted wrong may be right.

What this shows:

- **For Qwen4 with thinking on, asking twice halves the silent errors among the answers shown,** and holds back
  one right answer in ten. Of the measures we have, it is the only one that reaches the errors that remain there.
- **It needs a model whose errors vary.** With thinking off, Qwen4's errors repeat more often (0.75), and it
  holds back one right answer in five. Without definitions, Sonnet gives the same wrong answer twice (18 of its
  20 and 18 of 19 silent answers were repeated exactly). Asking twice adds to definitions and rules, and
  replaces neither.
- **Two languages do worse than one language twice:** the errors fall to 62–95% of what they were, not to half,
  and up to a third of right answers are held back. These are other questions and no definitions, so the
  comparison is not exact; but nothing here suggests that a second language is the better check.

## 2. What a person sees

- **The two agree:** the answer, as today. Nothing says it was asked twice, unless the person asks.
- **They differ:** no answer is shown as *the* answer. Instead: "Two attempts gave different answers", the two
  answers side by side, what each did differently in plain words (the conditions, the grouping, the sign), and
  an offer to ask a third time or to pick one. Often the difference is a reading of the question, and then it
  is a question back to the person: "did you mean orders that were confirmed, or all of them?" This is close to
  `readings` (`fork_and_save.md`), arrived at from the other side. It differs in that the two attempts are two
  programs the model wrote, compared leniently (§3), where readings are branches of one program, compared
  exactly. Both attempts should run in one snapshot, as readings do, so that a table changing between them
  cannot make them differ.
- **One of the two fails** (refused, or a check failed): the other is shown, with a note that only one attempt
  ran to an answer. Whether that is safe enough is measured too (§5).

## 3. What counts as the same answer

The same rows, in any order unless the question asks for one; columns matched by position, or in another order
when their values match; numbers equal to six significant digits; text without regard to case or surrounding
spaces; a date and its midnight the same. Two answers that differ only in a label ("Goods / Hydration" and
"Hydration") count as different, since one of them is wrong. Above 10,000 rows, the row counts and a checksum
over the rows, each made canonical (numbers and text as above, columns in a fixed order) and sorted, are
compared.

Neither table above used exactly this. The pilot's scorer (`eval/pilot/score.py`) is more lenient, since it
compares answers with expected ones: a number within half a unit of the expected answer's last decimal, a
month written as its first day, `Q1` as 1. The second table used six significant digits and the rule for the
50 kept rows. `catalog_definitions.md` §4 compares a definition's two queries more strictly still (columns by
position only; above 10,000 rows, not checked), since there both queries are meant to be the same one.

## 4. Where it lives

Pipette does not call models, so asking twice belongs to whatever does: the evaluation harness, an agent, or
the MCP tool when it exists. Pipette gives it two pieces:

1. `pipette agree a.json b.json`: two `run` outputs in, `same` or `different` out, with the rows found in only
   one of them, and (for Pipette programs) which stages differ. A library function does the same.
2. An arm in the evaluation harness that asks twice and reports the four numbers of §1.

The two attempts can run at the same time, so the wait stays one answer's. The model work doubles.

## 5. How we will know it works

Measured before any of §4 beyond the harness arm is built, with the thresholds written here first.

- **A1, no model calls:** what §1 did, on the cross-language pairs, written up with the numbers above.
- **A2, Qwen4-35B, thinking on, twice, on questions not used here:** 300 questions drawn at random (seed
  20261223) from BIRD train, which no analysis in this note touched (the untrained model is used, so its
  training on them does not matter), in Pipette (arm `pipette_conv`) and in SQL (`sql_conv`), each twice.
  LiveSQLBench test stays reserved for the paper. About 5 to 6 hours on one machine: thinking makes an answer take
  about 30 to 40 seconds, so 600 questions would take twice that.
- **Sampled, not greedy.** The pilot's two runs were greedy (temperature 0) and differed only through the
  server's numerical noise, which another setup may not have. Asking twice needs attempts that differ by
  design, so A2 samples at temperature 0.6 (Qwen's setting for thinking), with the two attempts as separate runs (the harness sends no seed to the model; its `--seed` only orders the questions). Its result may
  therefore differ from the pilot's in either direction.
- **Worth building** if, in at least one language, silent errors among the answers shown fall to at most 60% of
  what they are when one answer is shown, while at most 15% of right answers are held back. "Answers shown"
  are right or silently wrong ones; an attempt that failed is not an answer. When one attempt fails, the
  other is shown (§2), and that case is also reported on its own.
- Also reported, not thresholds: a third attempt, with two of three agreeing as the rule; how often only one
  attempt ran to an answer and that one was wrong; Sonnet on the same questions, to see how much is left
  for a strong model.

## 6. Decisions to make

1. **Measure A2 now?** Decided 23 December 2026: yes, run with the settings of §5. It needs no code.
2. **When the two differ, show both or neither?** Not decided: nothing is built. (The pick was both, side by side, and never as one answer.)
3. **Thresholds as in §5?** Used as written in A2. A3 kept the two limits, for Pipette only and against the mean of its two runs (§8).
4. **Build it?** Decided 24 December 2026: no, after A3 (§8). One attempt in each language gave a lower ratio but held back more
   right answers, and no test was planned for it. It would need its own, on new questions and with its marks set first.

## 7. Result of A2 (23 December 2026)

Run as written in §5: 300 questions, sha256 `c81357ce671ada3c…`, untrained Qwen4-35B (all adapters at scale 0),
thinking on, temperature 0.6, two runs per language, about 3 hours on one machine. Scored against BIRD train's own
gold answers, which no one has audited.

| Language | Silently wrong, one answer | Among answers shown, asking twice | Ratio | Right answers held back |
|---|---|---|---|---|
| Pipette (`pipette_conv`) | 30.3% (run 1), 31.0% (run 2) | 25.9% | 0.85, 0.83 | 6.9%, 7.0% |
| SQL (`sql_conv`) | 32.2%, 32.7% | 26.6% | 0.83, 0.81 | 5.0%, 4.5% |

**Against the threshold in §5, A2 fails**: the ratio is 0.81–0.85, where at most 0.60 was needed. Few right
answers are held back, well within the 15% allowed. Holding back an answer when the other attempt failed,
instead of showing it, changes little (ratio 0.79–0.82).

Why it does less than the pilot: most wrong answers come out the same twice. In Pipette, 60 of the 88 wrong
answers of run 1 agree with run 2, and in SQL 69 of 96. Only 3 (Pipette) and 1 (SQL) questions were right in
both runs and still held back because the two right answers differed.

Not thresholds, reported as §5 says:
- **One attempt only:** in Pipette 10 questions had one attempt fail, and the other answer was wrong in 6 of
  them; in SQL 2 questions, 1 wrong.
- **Pipette and SQL as the two attempts** (not pre-registered): ratio 0.65–0.75, with 8–11% of right answers held
  back. Closer, still above 0.60.
- **A third attempt and Sonnet:** not run.

**The gold answers weigh on this.** On 202 questions all four attempts agree with each other, and on 35 of those
they disagree with the gold answer. I read 8 of the 35: in 6 the gold answer is clearly wrong (it ignores a tie
the question asks to list, leaves out a column the question asks for, counts instead of listing, or joins the
wrong table), one is a hint that contradicts the question, and one is unclear. Wrong gold makes an agreeing pair
look silently wrong when it is right, so the ratio above is likely too pessimistic. How much is not known
without an audit, and an audit after seeing the result is not the pre-registered test: it would be reported
separately, as a post-hoc check.

**Post-hoc audit (rule written before any verdict was read).** The 123 questions on which any of the four
attempts was marked silently wrong go to two independent blind readers (Sonnet), who see the question, its
hint, the gold query and the gold rows, but no model's answer. A question's answer key changes only when both
readers judge the gold answer not correct (wrong or underdetermined); then an answer counts as right when it
matches any result of either reader's accepted queries, which include the gold one only for a reader who judged
it underdetermined. Every other question keeps BIRD's gold. The ratio and the share of right answers held back
are then recomputed exactly as above, and reported next to, not instead of, the pre-registered result.

**Audit result (post-hoc, not the pre-registered test).** The two readers gave the same verdict on 115 of the 123
questions (40 both correct, 55 both wrong, 20 both underdetermined). Both judged the gold answer not correct on
79 questions, so 79 of the 300 (26%) were re-keyed; one of 255 accepted queries failed to run. Against the
audited keys:

| Language | Silently wrong, one answer | Among answers shown, asking twice | Ratio | Right answers held back |
|---|---|---|---|---|
| Pipette | 13.1% (run 1), 13.4% (run 2) | 7.8% | 0.60, 0.58 | 8.3%, 7.6% |
| SQL | 18.5%, 19.3% | 14.4% | 0.78, 0.75 | 7.8%, 7.0% |

- **Pipette sits exactly on the line.** Run 1's ratio is 0.599 and its 95% bootstrap interval over questions is
  0.42–0.77, so whether it passes is a coin toss. Holding back the answer when the other attempt failed gives
  0.52–0.53 with 9–10% of right answers held back. SQL fails clearly (interval 0.65–0.91).
- **One answer, Pipette is silently wrong less often than SQL**: 14 questions silently wrong only in Pipette
  against 31 only in SQL in run 1 (sign test p = 0.016), 11 against 30 in run 2 (p = 0.004). Right answers do not
  differ significantly (26 against 17, p = 0.22). This holds for the untrained Qwen4 with the reference, on
  questions no one fitted Pipette to, but it rests on keys audited after the run.
- **Pipette and SQL as the two attempts:** ratio 0.34–0.60, with 9–16% of right answers held back.
- **What remains wrong when both runs agree:** 17 Pipette questions and 37 SQL ones.
- On 6 questions all four attempts agree and still miss the audited key.

So for Pipette the gold answers explain most of the gap to the pilot, and for SQL little of it. Whether asking twice is worth building for Pipette is
now undecided rather than refuted; a confirmatory test on fresh questions, with the audit rule fixed in advance,
would settle it.

## 8. A3, the confirmatory test (written 23 December 2026, before the run)

A2's audited result was post-hoc. A3 repeats it on fresh questions with everything fixed here first.

- **Questions:** 300 drawn with `random.Random(20261224).sample` from BIRD train minus A2's 300, sorted by id
  (file sha256 `ea4f57f103694561…`, 64 databases). No reader or model has seen them in this note's work.
- **Runs:** exactly A2's settings (§5): untrained Qwen4-35B with every adapter at scale 0, thinking on,
  temperature 0.6, arms `pipette_conv` and `sql_conv`, each run twice.
- **Audit, same rule as A2's:** every question on which any of the four attempts is silently wrong against BIRD's
  gold goes to two blind Sonnet readers with A2's brief unchanged (sha256 `a6f12520b3927fdd…`). They see the
  question, hint, gold query and gold rows, never a model's answer, and each works in its own directory. A
  question is re-keyed only when both judge the gold not correct; an answer is then right when it matches any
  result of either reader's accepted queries, which include the gold one only for a reader who judged it
  underdetermined. Every other question keeps BIRD's gold.
- **Primary results, on the audited keys:**
  1. **Ask twice, Pipette, §2 rule:** passes if silently wrong among answers shown is at most 0.60 of the mean of
     the two runs' one-answer rates, and the mean share of right answers held back is at most 15%.
  2. **One answer, Pipette against SQL:** Pipette is silently wrong less often if, pairing run 1 with run 1,
     questions silently wrong only in Pipette are fewer than those only in SQL with a two-sided sign test
     p < 0.05. Run 2 against run 2 is reported beside it.
- **Also reported, not thresholds:** the same on BIRD's raw gold; SQL under rule 1; the strict variant (hold
  back when the other attempt failed); Pipette and SQL as the two attempts; bootstrap intervals over questions
  (4000 resamples, seed 7); the share of questions re-keyed.
- **If A3 and A2 disagree,** A3 is the result, because it is the one fixed in advance.

### Result of A3 (24 December 2026)

Run as written above, with one departure in the scoring (below): 1,200 answers, no backend errors. The readers agreed on
109 of the 124 audited questions (63 both wrong, 28 both correct, 18 both underdetermined); both judged the gold
not correct on 92, so 92 of the 300 (31%) were re-keyed. All 287 accepted queries ran.

**Both primary results fail.**

| On the audited keys | Silently wrong, one answer | Among answers shown, asking twice | Ratio | Right answers held back |
|---|---|---|---|---|
| Pipette | 11.6% (run 1), 12.2% (run 2) | 7.7% | **0.65** (needed ≤ 0.60) | 8.9%, 8.5% |
| SQL | 14.3%, 17.0% | 11.0% | 0.70 | 8.9%, 6.0% |

1. **Ask twice, Pipette:** ratio 0.65 against the two runs' mean, so it fails, if narrowly (run 1 alone 0.66,
   bootstrap 0.47–0.87). Right answers held back, 8.7% on average, are within the 15% allowed.
2. **One answer, Pipette against SQL:** run 1 has 16 questions silently wrong only in Pipette and 25 only in SQL
   (p = 0.21), so it fails. Run 2, reported beside it: 9 against 24 (p = 0.014). Right answers: 22 against 21,
   and 22 against 13.

Reported, not thresholds:
- **BIRD's raw gold, asking twice:** ratio 0.89–0.91 for Pipette and 0.82–0.88 for SQL (A2: 0.83–0.85 and 0.81–0.83).
- **BIRD's raw gold, one answer:** no sign of a difference between the languages. Silently wrong only in Pipette against only
  in SQL: 20 against 16 in run 1 (p = 0.62) and 10 against 14 in run 2 (p = 0.54); in A2, 18 against 26
  (p = 0.29) and 13 against 21 (p = 0.23).
- **Strict variant** (hold back when the other attempt failed): Pipette 0.57, with 10.1% held back. That is inside both
  limits, but it was not the test.
- **Pipette and SQL as the two attempts:** ratio 0.39–0.60, with 9–15% of right answers held back.
- **Agreeing but wrong:** 17 Pipette questions and 29 SQL ones; on 6 all four attempts agree and miss the key.
- **A2 and A3 pooled, audited keys** (exploratory, not a test either run set out to make): one answer, silently wrong only in
  Pipette against only in SQL, 30 against 56 in run 1 (p = 0.007) and 20 against 54 in run 2 (p < 0.001).
- **Departure from §3:** the scorer compared the 50 rows a record keeps, not all rows, in A2 as well. An independent recheck
  re-ran the longer answers and compared them whole: Pipette's ratio becomes 0.64 with 7.2% held back, SQL's stays
  0.70, and the strict variant's is 0.56. Both tests still fail.
- **One key is unstable:** a sum over `real` values that changes slightly between runs. Were the three answers it
  touches counted wrong, the ratio would be 0.67 and run 1 would be 16 against 26 (p = 0.16).
- **Change from A2's audit:** each reader had a private working directory, after A2's readers collided on shared
  helper files. The brief itself was unchanged.

**What this means.** Asking twice in one language lowers the rate of silent errors among the answers shown by about a third
(0.65 in Pipette, 0.70 in SQL), not the 40% set as the bar, for 6–9% of right answers held back. The miss is narrow:
with 18 wrong answers among the 259 shown, instead of 20, Pipette would have passed. Of the 20, 17 came out the same twice and
3 were shown because the other attempt failed. In SQL all 29 came out the same twice.

Whether Pipette is silently wrong less often than SQL on one answer is not settled. On the audited keys it is, in both runs of A2
and A3, significantly in three of the four, but not in the one that was the test (A3's run 1). On BIRD's
own gold there is no significant difference in any of them. The four are two sets of questions run twice, not four
independent tests.
