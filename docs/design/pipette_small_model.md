# Pipette on a small local model: experiment plan

**Status:** plan, written 2026-12-12 and kept as written. What ran since: SFT of Qwen3.5-4B (S1, S2
and P1, `eval/results/2026-12-16-small-model/`) and of Qwen4-35B-A3B
(`eval/results/2026-12-22-qwen4-35b/`), which trained at 130-150 tokens/s with `train/sft.py`, far
faster than §2 and §3 assumed. Not run: the other sizes, S1g, constrained decoding and RL. Follows the Pipette design
(`docs/design/pipette.md`) and the technical report draft (`paper/`).

## 1. The claim to test

> A small model, post-trained on Pipette and run on one local machine, answers database
> questions about as accurately as a frontier model, at a small fraction of the cost,
> and more accurately than the same small model post-trained on SQL.

The first two parts are the positioning; the third is what makes Pipette, and not the
training alone, responsible for it. The frontier runs already in the report showed that
frontier models need no help: plain SQL reaches 95-100% on the clean trap suite and both
languages score about 97% on audited BIRD (Fable 5.2). Small models are where a
constrained, checkable language has room to matter, and where the in-context cost of
teaching it (the reference in every prompt) disappears after training.

Either outcome is publishable as the report's second half:
- Pipette arm beats SQL-with-checks arm: the language carries value at small scale.
- It doesn't, but SQL-with-checks beats plain SQL: the checks are what transfer, and they
  should be shipped for SQL.
- Neither: training alone closes the gap, and the report says so.

## 2. Hardware: what the training machine is, and what it already runs

Measured on 2026-12-12 by looking at the machine, not by running anything:

- AMD Ryzen AI Max+ 395 (Strix Halo, gfx1151), 128 GB unified memory, 32 threads.
- PyTorch 2.14.1 on ROCm 7.2 (a separate training virtualenv), transformers 5.26, peft 0.22.
- Training today is a LoRA on **Qwen4-35B-A3B** (`pilot_train_pi.py`: HF Trainer, bf16,
  gradient checkpointing, batch 1). The last pilot (`pilot-pi2.log`) ran 14 optimizer
  steps in 4 h 41 min, about **1,024 s per step**. That pace rules out the
  ~10,000-example SFT and the rollout-heavy RL this plan needs, on that model.
- Inference is llama.cpp (`llama-server`) serving GGUF weights with LoRA adapters
  converted to GGUF. llama.cpp supports GBNF grammars, which is the route to constrained
  decoding (§6).
- The machine is shared with other model work, and `llama-server` holds about 20 GB. GPU phases need agreed time windows (§8).

## 3. Base model

**Pick: the Qwen3.5 dense small models, 0.8B, 2B, 4B and 9B, with 4B as the primary.**

- One family, four sizes, one tokenizer and one chat template: the scale curve (does the
  language's advantage grow as the model shrinks?) is measured without a family change
  confounding it. The survey's evidence predicts the advantage is largest at the bottom.
- Apache 2.0, with base and instruct checkpoints published (released 2026-03-02).
- Qwen3.5 uses a hybrid linear-attention architecture. the training machine's stack already runs the
  flash-linear-attention kernels (earlier 27B probes on the same machine), which should carry
  over; the Phase 3 smoke test confirms it.
- Full fine-tuning is affordable at 4B: bf16 weights, gradients and AdamW states come to
  about 64 GB, within 128 GB. LoRA stays the default for comparability across sizes; a
  full fine-tune of the 4B is one extra arm if LoRA plateaus.

Not chosen, and why:
- **Qwen4-35B-A3B.** Already cheap at inference (about 3B active per token), but too slow
  to train here (§2), and there is no Qwen4 dense small model yet. Kept as an optional top
  rung: one SFT per language if time allows.
- **A Qwen3.8 small model.** No official one; the 4B and 9B on Hugging Face are third-party
  distillations.
- **Gemma 4 E4B.** A good second family to show the result is not Qwen-specific. Deferred
  to after the main result.
- **SQL specialists** (OmniSQL, Arctic-Text2SQL-R1, both on Qwen2.5-Coder). Not a base to
  train on, since the Pipette arm would start behind. Used instead as an external reference:
  what a dedicated SQL model of similar size scores on our held-out set (Arctic reports
  68.9% on BIRD dev at 7B; an independent harness measured 62.0%).

## 4. Data

### 4.1 Test sets, fixed before any training

Pipette was tuned by reading BIRD Mini-Dev misses, so Mini-Dev cannot be the headline test.

| Set | Size | Role |
|---|---|---|
| BIRD dev minus Mini-Dev | about 1,030 (1,534 dev, less Mini-Dev's overlap, to be matched by question text) | **primary**, never read during development |
| Audited Mini-Dev | 486 distinct | secondary: corrected answers, comparable with the frontier runs |
| Clean suite | 122 (63 traps, 59 ordinary) | silent-wrong-answer rate |
| LiveSQLBench-Base-Full v1 | 600 tasks, 22 databases | uncontaminated: see §4.4 |

BIRD dev's 11 databases are disjoint from train's 69, so the primary set also holds out the
databases. The frontier models are re-run on the primary set (Sonnet 5.5 in both languages,
Haiku 5.5 too) so every comparison is on the same questions.

Errors in BIRD dev's gold answers are left in: both arms face them equally, the audit
showed they cap any arm near 87%, and fixing them would mean reading the test set. Only
the paired difference between arms is interpreted; absolute scores are reported with the cap.

### 4.2 Training questions

BIRD train: 9,428 questions over 69 SQLite databases.

1. **Convert the 69 databases to PostgreSQL.** Mini-Dev came with a PostgreSQL edition;
   train does not. A converter maps SQLite types and affinities, quotes identifiers, and
   declares the foreign keys SQLite has. Size to be measured.
2. **Distill both languages from one teacher.** Sonnet 5.5 (92% on audited Mini-Dev in
   both languages) writes a SQL answer and a Pipette answer for each training question,
   through the existing harness and `claude -p`, with the same repair turns the runs used.
3. **Keep an example only if its result matches BIRD's gold result** (gold run on the
   original SQLite database, scored as the harness scores).
4. **Train both arms on the same questions:** those where both the SQL and the Pipette
   answer matched. The arms then differ only in the target language. A third SQL arm
   trains on BIRD's own gold SQL for every question, the usual practice, as a check that
   distillation did not handicap SQL.
5. **Keep the repair turns as training data.** An example whose first answer was rejected
   and whose repaired answer matched becomes a two-turn example, so the model learns to use
   diagnostics.

Estimated teacher cost: about 19,000 conversations of 5,000-7,000 prompt tokens, about
110 M prompt tokens, mostly a cacheable prefix; at the concurrency the BIRD runs used,
roughly a day of wall time. Expected yield: 60-70% of questions in the shared set, so
about 6,000 examples per arm. Both numbers are estimates.

### 4.3 Prompt for trained models

The trained arms see the schema and the question only. The Pipette reference is dropped,
which is where the cost claim comes from: the report measured Pipette prompts at about
1.5 times SQL's, most of the difference being the reference.

### 4.4 Contamination

BIRD has been public since 2023, so any model may have trained on its questions and gold
SQL. That favours SQL, since no model has seen Pipette. Two pieces of evidence and one
remedy:

- **No sign of memorized gold in the frontier runs.** On the 66 Mini-Dev entries whose
  gold answer the audit found wrong, a model that had memorized the gold SQL would
  reproduce the wrong answer in SQL far more often than in Pipette. It does not: SQL
  reproduced it on 2-15 of 66 entries across the six final runs, Pipette on 4-19. This
  rules out verbatim recall of gold, not familiarity with BIRD's databases or style.
- **SQL's strength is not BIRD-specific.** On the clean suite, written for this project
  and never published, Sonnet and Fable scored 100% in plain SQL.
- **Remedy: add LiveSQLBench.** Built by the BIRD team on PostgreSQL, continuously
  updated and designed to stay out of training data; Base-Full v1 has 600 tasks over 22
  new databases with knowledge-base documents. It joins the primary set for the frontier
  re-runs and for the small models. To check before relying on it: whether its solutions
  are public or released on request, and its licence.

## 5. Arms

All on the same base model and the same training questions.

| Arm | Language | Training | At inference | Isolates |
|---|---|---|---|---|
| S0 | SQL | none | prompt | starting point |
| P0 | Pipette | none | prompt with reference | learnability at small scale |
| S1 | SQL | SFT, teacher SQL | 1 repair turn on errors | training alone |
| S1g | SQL | SFT, BIRD gold SQL | same | distillation vs. gold |
| **S2** | SQL | SFT, teacher SQL with check diagnostics | repair turns from the SQL checks | **the checks without the language** |
| **P1** | Pipette | SFT, teacher Pipette | repair turns from the compiler and probes | **the language** |
| P1c | Pipette | as P1 | grammar- and catalog-constrained decoding | what only a closed grammar gives |
| S3, P3 | both | S2 or P1 then GRPO, execution reward | as above | whether RL changes the picture |

**S2 is the arm the report's limitations section says was never run, and it decides the
paper.** It needs the SQL checks to exist (§7, Phase 1): the same data probes Pipette runs
(value spelling, ties at a LIMIT cut, nulls reaching a comparison, fan-out before SUM or
COUNT), applied to SQL text, returning the same diagnostics.

Scale: S0, P0, S1, S2 and P1 on all four sizes. P1c, S1g and the RL arms on the 4B only,
and the 9B if the 4B result is close.

## 6. Constrained decoding

- Generate a GBNF grammar from the Pipette parser, with table, column, relationship and
  known-value names from the question's catalog spliced in per question. llama.cpp then
  cannot emit an unknown name or a syntax error.
- The same can be done for SQL (schema-name-constrained SQL); if P1c gains, an S2c arm
  shows whether that gain is Pipette's or the constraint's.
- Measure the grammar's cost in decode speed; llama.cpp grammars slow sampling.

## 7. Phases

| Phase | Work | Needs the training GPU |
|---|---|---|
| 0 | Extract BIRD train and dev; match and remove Mini-Dev from dev; convert train DBs to PostgreSQL; verify gold runs | no |
| 1 | Build the SQL checks (S2's diagnostics) in the `pipette` crate; add an OpenAI-compatible backend to the harness for `llama-server` | no |
| 2 | Teacher distillation (§4.2); frontier runs on the primary set | no |
| 3 | Throughput smoke test on the 4B (one LoRA epoch on 500 examples), to replace the estimates below; then SFT of all arms and sizes | yes |
| 4 | Evaluate S0-P1 on the three test sets; decide on RL and P1c | inference only |
| 5 | GRPO (S3, P3) and constrained decoding (P1c) on the 4B | yes |
| 6 | Report: second half of the paper | no |

Phases 0-2 run now, on this machine and the API; the training machine is needed from Phase 3.

Compute estimate, before measuring: about 6,000 examples of 2,000-4,000 prompt tokens is
about 20 M tokens an epoch. At a guessed 500-1,500 tokens/s for a 4B LoRA on this GPU, that
is 4-11 hours an epoch; the 0.8B and 2B are faster and the 9B about twice as slow. The
Phase 3 smoke test replaces this guess before the schedule is fixed.

Measured 2026-12-12 (`train/sft.py`, Qwen3.5-4B, LoRA r=32 on every attention, linear-attention
and MLP projection, bf16, 300 throwaway examples with BIRD-length schema prompts, median 1,879
tokens): about 500 tokens/s with activations kept (`--no-checkpointing`, 8k-token micro-batches,
peak 70 GiB), about 340 tokens/s with activation recomputation (16k-token micro-batches, peak
17 GiB). A 16k-token micro-batch without recomputation ran out of memory. At 500 tokens/s an
epoch of about 16 M tokens takes about 9 hours. About 97% of each example's tokens are the
schema, which every question on a database shares; computing that prefix once per database
would cut this several-fold, but it needs gradients through the model's in-place recurrent
cache and is not done. RL's cost is
dominated by generating rollouts (8 per question), which is the slowest step on this
stack and the main schedule risk.

## 8. Measurements

- **Accuracy:** execution accuracy on each test set, first try and after repair; paired
  sign tests between arms on the same questions; the silent-wrong-answer rate on the
  clean suite.
- **Cost:** prompt and completion tokens per question; wall time per question on the training machine;
  energy per question (GPU power from `amdgpu_top` times wall time); the frontier's cost
  per question from its measured tokens at list price on the run date.
- **Training:** tokens/s, hours and peak memory per arm and size.

Power: with about 1,030 primary questions, a 3-point difference between two arms is
detectable when the arms disagree on about 10% of questions (typical of the BIRD runs so
far); 1-2 points is not.

## 9. Risks

- **The teacher's style is learned along with the language.** Both arms share the teacher,
  and S1g checks the SQL side against human-written gold.
- **Database conversion changes answers** (SQLite type affinity, text dates, case-insensitive
  LIKE). Gold runs on the original SQLite, so a conversion error lowers yield rather than
  mislabelling; the yield per database is reported.
- **BIRD train's gold has errors**, like dev's. Filtering by agreement with gold keeps
  examples where teacher and gold agree, which is not the same as correct; the S1g arm
  shows what training on unfiltered gold does.
- **Contamination:** Qwen3.5 may have seen BIRD. It affects both arms alike; it does not
  affect Pipette's novelty, since no model has seen Pipette.
- **The training machine is shared.** GPU phases are scheduled around other Qwen4 work on it.
- **RL on ROCm** is the least proven part of the stack; Phase 5 is conditional on Phase 4.
