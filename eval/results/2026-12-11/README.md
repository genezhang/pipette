# Runs of 2026-12-11

Backend `claude-cli`, three turns at most, one question per call.

- `*_v0a`: arms `sql_raw`, `sql_checklist`, `pipette`; the `pipette` binary built from
  `feat/pipette-runner` at `1220004d9`. Haiku 5.5 and Sonnet 5.5 on both sets, Fable 5.2 on
  the traps only.
- `*_v0b`: the `pipette` arm only, binary at `a456929b2` (three compiler defects found by
  the v0a run fixed; to-one navigation and expression aggregates added) and the prompt
  as committed with this directory.

The `claude` CLI was run without `--bare`, so each request also carried whatever the
CLI adds on its own (about 1,200 tokens on an empty prompt); it is the same for every arm.
`*.records.jsonl.gz` holds every reply, query, diagnostic and result.
