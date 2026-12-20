# Phase 3C — Production Conformance Evidence (Stage 2 + Stage 3)

**Status:** Stage 2/3 complete; Stage 4 (independent review) pending
**Gate 0:** Accepted by implementation owner on 2026-12-21; Stage 1 skipped (no production behavior gap found).

## Provenance (EBR)

| Item | Value |
|---|---|
| Repo | `mosaic-cognitive-lab/tar-runtime` |
| Branch | `phase-3c-tgm-conformance` (submission; target `main` via PR #1) |
| Source commit before tests | `161746610c0d098b3f56bc5e5f68e10896af80ff` (clean tree; production TGM conformant, no diff) |
| Test commit | `a377b4e` — `test: add permanent production conformance tests for ADR-021 TGM contract` |
| Guidance | `mosaic-cognitive-lab/ecosystem/docs/PHASE-3C-TGM-PRODUCTION.md` @ `4718b984d7b12c8f2f6b2cc562be460970961ad5` |
| Gap analysis | `mosaic-cognitive-lab/ecosystem/docs/PHASE-3C-BASELINE-GAP.md` @ `96f3360` (local branch `phase-3c-local`, not pushed) |
| ADR-021 | ecosystem branch `fase-3b-tgm-design` @ `a18ba49d369d151365a7a55f9173f8d0304db1f1`, **Accepted** |
| Toolchain | rustc/cargo 1.100.1; target `riscv32imc-unknown-none-elf` |
| Host | Windows (PowerShell) |

## Production change

**None.** `crates/tar-control/src/tgm.rs` is unchanged from the baseline commit. The accepted ADR-021 contract (A2+B1+C1+D1+E1) was already implemented; Stage 1 was skipped by owner decision. The only source addition is the permanent test file `crates/tar-control/tests/tgm_conformance.rs`.

## Permanent conformance tests (production API only)

File: `crates/tar-control/tests/tgm_conformance.rs` (8 tests). All call `GoalManager` / `GoalState` / `TarError` from the production `tar_control` crate; no model or test-only implementation.

| Test | Contract covered |
|---|---|
| `parent_failure_preserves_every_child_state` | A2+B1: Pending/Active/Done/Failed children unchanged after `fail(parent)` |
| `pending_child_starts_after_parent_failure` | B1: Pending child can `start` after parent failure |
| `active_child_completes_after_parent_failure` | B1: Active child can `complete` after parent failure |
| `nested_descendants_independent_after_ancestor_failure` | A2+B1: root/child/grandchild stay independent; descendants continue lifecycle |
| `failed_parent_rejects_terminal_mutations` | C1: Failed parent rejects start/complete/fail/set_progress/set_priority/add_subgoal; Done immutable |
| `parent_completion_accepts_failed_children` | Contract 7: Done and Failed children both count as terminal; non-terminal child still blocks |
| `next_ready_deterministic_after_ancestor_failure` | Contract 9: priority desc, GoalId tie-break, after ancestor failure; failed ancestor never selected |
| `invariants_hold_under_failed_parent` | progress bounds, acyclic parent-child, fixed-capacity under failed parent |

Note: one initial test expectation was wrong — an `Active` goal with no non-terminal child remains eligible for `next_ready` per the spec. The test was corrected to block that goal with a pending child before checking tie-break ordering. **No production code was changed in response.**

## Validation results (at test commit `a377b4e`)

| Command | Result |
|---|---|
| `cargo test -p tar-control --test tgm_conformance` | exit 0; 8 passed, 0 failed |
| `cargo test --workspace` | exit 0; **69 passed, 0 failed** (61 baseline + 8 conformance), 20 suites, 0 doc tests |
| `cargo check --workspace` | exit 0 |
| `cargo check -p tar-control --target riscv32imc-unknown-none-elf` | exit 0 |
| `rustfmt --edition 2021 --check crates/tar-control/tests/tgm_conformance.rs` | exit 0 |
| `cargo fmt -p tar-control -- --check` (baseline) | exit 0 |
| `cargo clippy -p tar-control --all-targets -- -D warnings` | exit 101 — pre-existing `tar-core/src/in_memory.rs:199` lint (`unnecessary_map_or`); out of scope, recorded in gap analysis G-03; `tar-core` unchanged |

## Evidence level

- **Host verified:** yes (69 tests, check, format).
- **Target build verified:** yes (`riscv32imc-unknown-none-elf` check for `tar-control`).
- **Emulator verified:** not re-run in Phase 3C; no hardware-specific behavior changed.
- **Physical hardware verified:** not re-run in Phase 3C; Phase 3B evidence remains for the named ESP32-C3 board only. No new board claim is made.

## Remaining gates

- Stage 4: independent review. Hy4 (implementer) is not the reviewer; no second model/judge configured yet. Status must stay honest until then.
- Stage 5: freeze SHA, update roadmap/status, create Phase 3C closure record after review acceptance.
