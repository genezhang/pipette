# Qwen4-35B-A3B runs, 2026-12-17 to 2026-12-22

A mixture-of-experts model of about 3B active parameters per token, LoRA-trained and served on one
machine (Ryzen AI Max+ 395, 128 GB unified memory). Thinking off, temperature 0, at most 3 turns.
"Correct" counts answers right on the first try or after a repair turn; "wrong, silent" is an answer
that ran and was wrong; "failed" is no answer. p is an exact two-sided sign test on the questions
where the two runs differ; 80 tests are reported here, so a single p just under 0.05 is weak
evidence. The 4B runs are in `../2026-12-16-small-model/`.

## What the runs show

1. **On ordinary questions, trained SQL is better than trained Pipette.** On BIRD dev it is right on
   72.5% against 66.3% (p < 0.001) and silently wrong less often (27.4% against 31.8%, p < 0.001).
   The clean suite says the same. At 4B the two languages had tied on BIRD dev. Pipette did gain from
   training: P1 beats the untrained model with the reference, on the same compiler (67.1% against
   64.5%, p = 0.029).
2. **On the same questions over JSON columns, the order changes.** Moving some columns of BIRD dev's
   tables into JSON cost trained SQL 7.6 points and trained Pipette 1.1. Pipette is then silently
   wrong less often (28.3% against 33.0%, p < 0.001) and fails more often (3.3% against 0.4%,
   p < 0.001); its lead in correct answers, 68.3% against 66.6%, is not significant (p = 0.22).
3. **The JSON training data probably helped where the JSON looks like the training data.** P3 beats
   P1, the same model without that data, on the JSON-column set (p = 0.040; p = 0.013 on the questions
   that need a JSON path). It does not on LiveSQLBench (p = 0.65), whose JSON was not made by our tool.
4. **On LiveSQLBench, Pipette is silently wrong less often and fails more.** 50.0% silent against
   71.2% for trained SQL (p < 0.001), with 23.1% failed against 4.8%; correct answers do not differ
   significantly. The gap remains when SQL gets the strict checks (64.4% silent, p < 0.001). About a
   quarter correct is not usable accuracy in either language.
5. **Failing on every unstated null policy does not pay for SQL.** Strict checks lowered BIRD
   accuracy (70.8% against 72.5%, p = 0.002) without fewer silent errors. On LiveSQLBench there is weak
   evidence that they turned some silent errors into failures (64.4% against 71.2% silent, p = 0.038).

What these runs cannot say:

- **How much training changed SQL.** The untrained runs' prompts carry the benchmark's answer
  conventions (which columns to return, one row on ties, follow the hint exactly) and the trained
  runs' prompts do not. So S3's 72.5% against 69.5% on BIRD dev and 24.0% against 31.7% on
  LiveSQLBench mix training with the prompt. Pipette's comparisons with the untrained model have the
  same difference. P3 against S3 does not: their prompts differ only in the language's name and in
  how the schema is written.
- **Whether the language or its checks make the difference on JSON columns.** P3's programs pass
  Pipette's checks and get their messages; S3 sees only database errors. SQL with checks was not run
  on that set.

## Runs

| Name | Language | Trained on | Examples |
|---|---|---|---|
| Untrained | both | nothing; both prompts carry the benchmark's answer conventions, and the Pipette prompt the language reference | |
| P1 | Pipette | 3,600 of the questions the 4B models trained on (BIRD train and coverage questions) | 4,011 |
| P3 | Pipette | P1's data, and 1,584 BIRD train questions on databases with JSON columns | 5,739 |
| S3 | SQL | the same questions as P3 | 5,390 |
| S3 + strict checks | SQL | S3's weights; its SQL runs through `pipette run --lang sql`, null findings as errors | |

There is no SQL model matching P1, so only P3 and S3 are compared across languages.

- **Training.** `train/sft.py`, one epoch, LoRA rank 32 on attention and each layer's shared expert,
  FP8 base weights, `--batch-tokens 16384 --grad-accum 2`; examples over 8,192 tokens left out (216
  each for P3 and S3). P1 took 13 hours, P3 17.4 and S3 14.6.
- **JSON examples.** Made by `train/json_repack.py` from BIRD's training databases. P1 answered 3,000
  questions in Pipette (2,096 right) and the untrained model answered them in SQL (1,753 right); the
  1,584 both got right are used. The BIRD and coverage examples are the teacher's (Sonnet 5.5) and the
  4B models' own, from the 4B round.
- **Serving.** llama.cpp, a 4-bit GGUF (Q4_K_XL) of the base model with the adapter applied at run time.

**The compiler changed during these runs**, and Pipette's scores depend on it. SQL runs do not use it,
except the strict checks.

| Build | Differs by | Pipette runs |
|---|---|---|
| A (12-13) | before the silent-error checks of #9 | untrained and P1 on the clean suite and BIRD dev; LiveSQLBench rows marked A |
| B (12-18) | JSON structure and typed paths (#10), with catalogs regenerated to list JSON keys | LiveSQLBench rows marked B |
| C (12-19) | more silent-error checks (#12), catalogs regenerated | every P3 run; every run on JSON columns; LiveSQLBench rows marked C |
| D (12-21) | `where_never_true`, `all_fallback` (#14) | the strict checks on SQL only |

So P3 against P1 or the untrained model, on the clean suite and BIRD dev, mixes training with a newer
compiler. The comparisons on JSON columns and in LiveSQLBench's C rows do not.

## Clean suite (122)

| Run | n | First try | Correct | Wrong, silent | Failed | Prompt tokens | Output tokens |
|---|---|---|---|---|---|---|---|
| Untrained, SQL | 122 | 96.7% | 96.7% | 3.3% | 0.0% | 1795 | 59 |
| Untrained, Pipette + reference | 122 | 72.1% | 88.5% | 7.4% | 4.1% | 4557 | 72 |
| P1: Pipette | 122 | 81.1% | 88.5% | 6.6% | 4.9% | 2650 | 50 |
| P3: Pipette, JSON data added | 122 | 81.1% | 87.7% | 10.7% | 1.6% | 2550 | 144 |
| S3: SQL, JSON data added | 122 | 97.5% | 98.4% | 1.6% | 0.0% | 1607 | 60 |
| S3 + strict checks | 122 | 89.3% | 96.7% | 2.5% | 0.8% | 1774 | 68 |

| First | Second | Right: only first / only second | p | Silently wrong: only first / only second | p |
|---|---|---|---|---|---|
| P3 | S3 | 2 / 15 | 0.002 | 13 / 2 | 0.007 |
| P3 | Untrained SQL | 1 / 12 | 0.003 | 10 / 1 | 0.012 |
| S3 | Untrained SQL | 4 / 2 | 0.688 | 2 / 4 | 0.688 |
| P3 | P1 | 6 / 7 | 1.000 | 10 / 5 | 0.302 |
| P3 | Untrained Pipette | 8 / 9 | 1.000 | 10 / 6 | 0.454 |
| S3 + strict checks | S3 | 1 / 3 | 0.625 | 2 / 1 | 1.000 |

P3's 144 output tokens come from one question that ran to the token limit three times; the other 121
average 46.

## BIRD dev without Mini-Dev (977)

| Run | n | First try | Correct | Wrong, silent | Failed | Prompt tokens | Output tokens |
|---|---|---|---|---|---|---|---|
| Untrained, SQL | 977 | 66.4% | 69.5% | 30.2% | 0.3% | 2444 | 65 |
| Untrained, Pipette + reference | 977 | 48.4% | 64.5% | 30.5% | 5.0% | 5409 | 79 |
| P1: Pipette | 977 | 61.7% | 67.1% | 29.6% | 3.3% | 2997 | 51 |
| P3: Pipette, JSON data added | 977 | 61.9% | 66.3% | 31.8% | 1.8% | 2846 | 47 |
| S3: SQL, JSON data added | 977 | 70.5% | 72.5% | 27.4% | 0.1% | 2099 | 52 |
| S3 + strict checks | 977 | 55.3% | 70.8% | 28.4% | 0.8% | 2765 | 69 |

| First | Second | Right: only first / only second | p | Silently wrong: only first / only second | p |
|---|---|---|---|---|---|
| P3 | S3 | 22 / 82 | <0.001 | 74 / 31 | <0.001 |
| P3 | Untrained SQL | 53 / 84 | 0.010 | 79 / 63 | 0.208 |
| S3 | Untrained SQL | 69 / 40 | 0.007 | 42 / 69 | 0.013 |
| P3 | P1 | 39 / 47 | 0.451 | 58 / 36 | 0.030 |
| P3 | Untrained Pipette | 71 / 53 | 0.127 | 73 / 60 | 0.298 |
| P1 | Untrained Pipette | 79 / 53 | 0.029 | 54 / 63 | 0.460 |
| S3 + strict checks | S3 | 5 / 21 | 0.002 | 19 / 10 | 0.136 |

## BIRD dev with JSON columns (748)

`train/json_repack.py` applied to BIRD dev's databases, which no training saw (10 of the 11; `toxicology` was skipped). It keeps a question
only when its gold answer is verified on the changed database, which leaves 748 of 977; 553 of them
need a JSON path. Both prompts describe each JSON column in the same words, and every key a question
needs is in both.

| Run | n | First try | Correct | Wrong, silent | Failed | Prompt tokens | Output tokens |
|---|---|---|---|---|---|---|---|
| Untrained, SQL | 748 | 60.3% | 66.4% | 33.6% | 0.0% | 2814 | 78 |
| Untrained, Pipette + reference | 748 | 36.6% | 59.9% | 35.8% | 4.3% | 6483 | 115 |
| P1: Pipette | 748 | 58.8% | 66.0% | 31.3% | 2.7% | 3310 | 53 |
| P3: Pipette, JSON data added | 748 | 62.2% | 68.3% | 28.3% | 3.3% | 3088 | 51 |
| S3: SQL, JSON data added | 748 | 64.3% | 66.6% | 33.0% | 0.4% | 2407 | 62 |

| First | Second | Right: only first / only second | p | Silently wrong: only first / only second | p |
|---|---|---|---|---|---|
| P3 | S3 | 55 / 42 | 0.223 | 32 / 67 | <0.001 |
| P3 | Untrained SQL | 71 / 57 | 0.250 | 47 / 86 | <0.001 |
| S3 | Untrained SQL | 48 / 47 | 1.000 | 46 / 50 | 0.760 |
| P3 | P1 | 39 / 22 | 0.040 | 26 / 48 | 0.014 |
| P3 | Untrained Pipette | 93 / 30 | <0.001 | 36 / 92 | <0.001 |

The 553 questions that need a JSON path:

| Run | n | First try | Correct | Wrong, silent | Failed | Prompt tokens | Output tokens |
|---|---|---|---|---|---|---|---|
| Untrained, SQL | 553 | 55.9% | 62.4% | 37.6% | 0.0% | 2921 | 84 |
| Untrained, Pipette + reference | 553 | 28.9% | 53.7% | 41.0% | 5.2% | 6865 | 133 |
| P1: Pipette | 553 | 54.2% | 62.0% | 35.1% | 2.9% | 3376 | 57 |
| P3: Pipette, JSON data added | 553 | 58.4% | 65.3% | 30.6% | 4.2% | 3129 | 55 |
| S3: SQL, JSON data added | 553 | 60.4% | 62.7% | 36.7% | 0.5% | 2486 | 67 |

| First | Second | Right: only first / only second | p | Silently wrong: only first / only second | p |
|---|---|---|---|---|---|
| P3 | S3 | 45 / 31 | 0.135 | 21 / 55 | <0.001 |
| P3 | Untrained SQL | 62 / 46 | 0.149 | 37 / 76 | <0.001 |
| S3 | Untrained SQL | 44 / 42 | 0.914 | 41 / 46 | 0.668 |
| P3 | P1 | 33 / 15 | 0.013 | 16 / 41 | 0.001 |
| P3 | Untrained Pipette | 84 / 20 | <0.001 | 27 / 85 | <0.001 |

### The same 748 questions on the original columns

| Run | n | First try | Correct | Wrong, silent | Failed | Prompt tokens | Output tokens |
|---|---|---|---|---|---|---|---|
| Untrained, SQL | 748 | 70.6% | 73.5% | 26.3% | 0.1% | 2552 | 63 |
| Untrained, Pipette + reference | 748 | 51.5% | 68.9% | 28.1% | 3.1% | 5448 | 77 |
| P1: Pipette | 748 | 63.5% | 69.0% | 28.7% | 2.3% | 3087 | 52 |
| P3: Pipette, JSON data added | 748 | 64.8% | 69.4% | 29.3% | 1.3% | 2874 | 45 |
| S3: SQL, JSON data added | 748 | 72.5% | 74.2% | 25.7% | 0.1% | 2229 | 51 |

| First | Second | Right: only first / only second | p | Silently wrong: only first / only second | p |
|---|---|---|---|---|---|
| P3 | S3 | 14 / 50 | <0.001 | 46 / 19 | 0.001 |

What moving the columns into JSON did to each run:

| Run | Right: only original / only JSON | p | Silently wrong: only original / only JSON | p |
|---|---|---|---|---|
| Untrained SQL | 74 / 21 | <0.001 | 20 / 74 | <0.001 |
| Untrained Pipette | 104 / 37 | <0.001 | 39 / 97 | <0.001 |
| P1 | 52 / 30 | 0.020 | 29 / 48 | 0.040 |
| P3 | 23 / 15 | 0.256 | 26 / 19 | 0.371 |
| S3 | 67 / 10 | <0.001 | 11 / 66 | <0.001 |

S3 lost 67 questions it had right on the original columns; P3 was right on 39 of those. Of the
62 that need a JSON path, S3's SQL reads no JSON field in 18. In the 14 we read, the usual mistake was using a similar
plain column or key in place of the one that had moved (`asciiname` for the card's name).

**Limits.** The same tool made this test and the JSON training data, so it measures databases the
models never saw, not a kind of JSON they never saw. LiveSQLBench is the test of that, and there P3
gained nothing measurable.

## LiveSQLBench dev (208)

148 of the 208 questions use JSON in their reference SQL.

| Run | n | First try | Correct | Wrong, silent | Failed | Prompt tokens | Output tokens |
|---|---|---|---|---|---|---|---|
| Untrained, SQL | 208 | 19.2% | 31.7% | 65.4% | 2.9% | 8273 | 470 |
| Untrained, Pipette + reference (build A) | 208 | 9.1% | 19.7% | 33.2% | 47.1% | 16990 | 613 |
| the same (build B) | 208 | 11.5% | 26.0% | 50.0% | 24.0% | 15527 | 537 |
| the same (build C) | 208 | 11.5% | 28.8% | 42.3% | 28.8% | 15653 | 517 |
| P1: Pipette (build A) | 208 | 11.5% | 18.8% | 34.6% | 46.6% | 13101 | 309 |
| the same (build B) | 208 | 18.3% | 25.0% | 48.6% | 26.4% | 11118 | 298 |
| the same (build C) | 208 | 18.3% | 25.5% | 46.2% | 28.4% | 11400 | 304 |
| P3: Pipette, JSON data added | 208 | 17.3% | 26.9% | 50.0% | 23.1% | 11015 | 260 |
| S3: SQL, JSON data added | 208 | 18.8% | 24.0% | 71.2% | 4.8% | 7748 | 420 |
| S3 + strict checks | 208 | 13.5% | 22.1% | 64.4% | 13.5% | 9927 | 496 |

| First | Second | Right: only first / only second | p | Silently wrong: only first / only second | p |
|---|---|---|---|---|---|
| P3 | S3 | 19 / 13 | 0.377 | 14 / 58 | <0.001 |
| P3 | Untrained SQL | 12 / 22 | 0.121 | 17 / 49 | <0.001 |
| S3 | Untrained SQL | 9 / 25 | 0.009 | 28 / 16 | 0.096 |
| P3 | P1 (C) | 11 / 8 | 0.648 | 29 / 21 | 0.322 |
| P3 | Untrained Pipette (C) | 12 / 16 | 0.572 | 37 / 21 | 0.048 |
| S3 + strict checks | S3 | 7 / 11 | 0.481 | 13 / 27 | 0.038 |
| S3 + strict checks | P3 | 12 / 22 | 0.121 | 51 / 21 | <0.001 |
| Untrained Pipette (B) | Untrained Pipette (A) | 16 / 3 | 0.004 | 44 / 9 | <0.001 |
| Untrained Pipette (C) | Untrained Pipette (B) | 11 / 5 | 0.210 | 13 / 29 | 0.020 |
| P1 (B) | P1 (A) | 15 / 2 | 0.002 | 40 / 11 | <0.001 |
| P1 (C) | P1 (B) | 4 / 3 | 1.000 | 10 / 15 | 0.424 |

## Files

One summary per run. Per-question records are not committed, because they quote benchmark text. A
smoke run that served the base model by mistake is excluded. The LiveSQLBench test half was not used.
