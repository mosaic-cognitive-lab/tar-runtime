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

The checkout used for the experiment contained no ADR-021 document or matching
reference; the hypotheses above were therefore taken from the request's
explicit summary, not from an independent review of the ADR text. They were
checked afterwards against ADR-021, which is **Accepted** in the `ecosystem`
repository at commit `a18ba49d369d151365a7a55f9173f8d0304db1f1` (branch
`fase-3b-tgm-design`) with normative choices A2 + B1 + C1 + D1 + E1; no mismatch
was found. The starting repository revision was
`43a7487c46e732b5b76a7ca97c9581f17c34ef65` (`main`, 61 baseline tests). The
tested experiment code is committed at
`9c913a1bda68c5543179d6e4f36af63edabb665c` on branch
`fase-3b-tgm-design`; the original report was committed at
`1e4ebaa5e98af9eb020efcac122a773580ab7700`.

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

The full workspace test run passed **67 tests, 0 failed**: 61 baseline tests on
`main` plus the 6 new experiment tests. The earlier figure of 70 was a counting
error; a re-run at commit `1e4ebaa5e98af9eb020efcac122a773580ab7700` confirmed
67 passed, 0 failed. Doc-test suites reported zero tests. `cargo check --workspace` passed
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

No mismatch with the Accepted ADR-021 choices A2 + B1 + C1 + D1 + E1 was
observed on the host. The TGM production API, enum, and implementation were not
changed. The tests do not—and cannot through this public API—exercise a
cancellation, retry, or recovery mechanism that does not exist; their absence
was checked by inspection of the TGM API.

The original experiment only had `x86_64-unknown-linux-gnu` installed, so the
configured `riscv32imc-unknown-none-elf` target was not built at that time.
Follow-up validation (2026-12-21) on the same commit
`1e4ebaa5e98af9eb020efcac122a773580ab7700`, with the target installed, passed:

- `cargo check -p tar-control --target riscv32imc-unknown-none-elf`
- `cargo check -p tar-edge-c3 --target riscv32imc-unknown-none-elf`
- `cargo build --release -p tar-edge-c3 --bin tar-edge-c3 --features firmware
  --target riscv32imc-unknown-none-elf` (ELF 225,780 bytes), then
  `espflash save-image --merge --chip esp32c3 --flash-size 4mb` (merged image
  4,194,304 bytes).
- `python scripts/check_phase2b.py`: 3/3 checks passed (Python step skipped:
  `experiments` repo is separate).

The merged firmware image was loaded into ESP-EMU v1.5.0 at
`http://localhost:8001/` with chip `esp32c3`. The RISC-V firmware booted and
produced UART output. The emulator tab retained RTC state, so this run entered
the deep-sleep wake branch (`rtc_marker=0x54415245`,
`wake_cause_timer=true`, `wake_at_utc_ms=1700000002000`) with 25 wake
heartbeats — not the POWERON cold-boot alert trace; that earlier trace is in
`crates/tar-edge-c3/evidence/edge-trace-full.txt`. Raw UART and a screenshot
are in `crates/tar-edge-c3/evidence/edge-phase3b-riscv-c3-uart.txt` and
`edge-phase3b-riscv-c3.png`. This is emulator execution of the RISC-V image,
not a physical-board run.

Hardware verification on COM3 was subsequently completed (2026-12-21). The
same RV32IMC ELF (SHA256
`50FA8F960DA094139A9AE83E8EB25DA11528C0E424912E80ED3594C5333A70CF`) was
flashed with `espflash flash --port COM3 --chip esp32c3 --non-interactive
--monitor` ("Flashing has completed!", espflash 4.7.0). The board reported
chip `esp32c3` rev v0.4, 4 MB flash, MAC `9c:13:9e:74:89:cc`. Hardware UART
captured a cold boot with the 2 TCMP alert frames (88 bytes, CRC ok) and
`SLEEP_UNTIL rtc_deep_sleep armed_ms=1500 marker=0x54415245`. Polling USB PnP
without opening the port showed COM3 present -> absent at 03:27:07.755 ->
present again at 03:27:09.641 (1.886 s), evidencing the RTC-timer wake. Raw
evidence: `crates/tar-edge-c3/evidence/edge-phase3b-hw-c3-com3.txt`,
`-monitor.log`, `-pnp.log`.

The RTC-wake branch was subsequently promoted from inferred to **directly
verified** on hardware. A repeatable check, `scripts/verify_com3_wake.py`,
opens COM3 with Win32 `CreateFile` and `DTR_CONTROL_DISABLE` /
`RTS_CONTROL_DISABLE` (no control-line transition on open), reads through the
deep-sleep USB drop, and reopens when the port re-enumerates. The board UART
then printed `TAR-EDGE-C3 wake heartbeat 1/25` through `25/25` and
`TAR-EDGE-C3 idle after wake (heartbeat stopped)` — direct proof that the
firmware executed the RTC-wake branch. Result: PASS (heartbeat, heartbeat_25,
idle_after_wake, usb_reopened). Raw evidence:
`crates/tar-edge-c3/evidence/edge-phase3b-hw-c3-wake-uart.txt`.

The early `wake: RTC timer ...` line (printed before USB re-enumeration) was
not captured; the wake proof rests on the post-wake heartbeat sequence,
which the firmware deliberately emits for this purpose. Emulator execution
alone is not hardware verification; the HARDWARE VERIFIED claim rests on the
physical board runs.

## Recommendation

ADR-021 is already Accepted; no ADR status was changed by this experiment. The
host results, the follow-up RISC-V cross-compilation checks, the emulator run,
and the physical-board run on COM3 support the Accepted lifecycle semantics,
with no production fix indicated. This report is not independent confirmation
of the ADR text: the ADR was absent from the original checkout, and the
hypotheses were checked against it afterwards. Hardware verification is now
backed by the COM3 runs (cold boot, 2 TCMP alerts, SleepUntil, RTC wake via USB
PnP, and directly verified post-wake UART heartbeats); the emulator covered
the RTC-wake branch as a cross-check.
