# TGM Phase 3B Experiment Report

## Purpose and hypotheses

This isolated experiment evaluates the supplied ADR-021 recommendation set
A2 + B1 + C1 + D1 + E1:

- Failing a parent does not cascade a state transition to its children.
- Each child retains and advances its own lifecycle.
- Failed goals cannot be retried.
- The goal API provides no cancellation behavior.
- No automatic recovery changes terminal state.

The observable hypotheses are that a failed parent leaves pending, active, done,
and failed children unchanged; pending and active children can continue after
parent failure; a goal can complete after all its direct children are terminal,
including failed children; terminal parents reject new children; restart of a
failed goal is rejected; and `next_ready` returns a deterministic choice. A
grandchild case checks these lifecycle rules beyond one tree level.

## Method and isolation

The experiment is the integration test
`crates/tar-control/tests/tgm_phase3b_experiment.rs` (6 tests). It uses the
existing public `GoalManager` API and fixed-capacity instances. No production
file, public API, `GoalState` variant, dependency, ADR, `tar-core`, or
`tar-edge-c3` file was changed.

The repository checkout contained no ADR-021 document or matching reference;
the hypotheses above therefore come from the request's explicit summary, not
from an independent review of the ADR text. The starting repository revision
was `43a7487c46e732b5b76a7ca97c9581f17c34ef65` (`main`). The tested experiment
code is committed at
`9c913a1bda68c5543179d6e4f36af63edabb665c` on branch
`fase-3b-tgm-design`.

## Results

All six experiment tests passed. They demonstrate:

1. Parent failure preserves child `Pending`, `Active`, `Done`, and `Failed`
   states.
2. A pending child can start, and an active child can complete, after the
   parent fails.
3. A parent can complete when its children are terminal even when one child
   failed; the failed child remains failed.
4. Both `Done` and `Failed` parents reject `add_subgoal`; starting a failed
   goal is rejected and leaves it failed.
5. In a root-child-grandchild tree, failing the root does not prevent the
   child and grandchild from independently progressing, and a child can
   complete after its failed grandchild becomes terminal.
6. `next_ready` repeatedly chooses the highest-priority eligible goal and
   breaks equal-priority ties by lowest ID, including after ancestor failure.

The full workspace test run passed **70 tests, 0 failed** (including the 6 new
tests); doc-test suites reported zero tests. `cargo check --workspace` passed
on the installed `x86_64-unknown-linux-gnu` target. The explicit
`cargo check -p tar-control --lib --target x86_64-unknown-linux-gnu` also
passed. The TGM crate declares `#![no_std]` and its production source uses
fixed-capacity storage; this experiment introduced no heap-backed production
code. The unchanged TMR and scheduler-related workspace tests passed as part
of the same workspace run.

`rustfmt --edition 2021 --check
crates/tar-control/tests/tgm_phase3b_experiment.rs` and `git diff --check`
passed. A workspace-wide `cargo fmt --all -- --check` was also attempted, but
it reports formatting differences in pre-existing, untouched files across
`tar-core`, `tar-store-host`, and `tar-wire` as well as an initial formatting
issue in the experiment; the experiment file was formatted and its targeted
check then passed. No unrelated files were formatted or changed.

## Findings and limitations

No mismatch with the supplied A2 + B1 + C1 + D1 + E1 behavior was observed on
the host. The TGM production API, enum, and implementation were not changed.
The tests do not—and cannot through this public API—exercise a cancellation,
retry, or recovery mechanism that does not exist; their absence was checked by
inspection of the TGM API. Likewise, a host check does not establish an
embedded-target build: only `x86_64-unknown-linux-gnu` was installed, so the
configured `riscv32imc-unknown-none-elf` target was not built.

## Recommendation

The observed host behavior is ready to support a follow-on ADR-021 decision for
the listed lifecycle semantics, with no production fix indicated by this
experiment. Do not treat this report as independent confirmation of the
complete ADR because the ADR text was absent from the checkout, or as embedded
target evidence. Review the report against the ADR itself and run the relevant
embedded-target build before relying on platform-specific compatibility. No
ADR status was changed.
