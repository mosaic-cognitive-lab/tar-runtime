#!/usr/bin/env python3
"""One-command Phase 2B check: Rust workspace, edge properties, RISC-V check, Python tests.

Usage (from repo root):
    python scripts/check_phase2b.py
    python scripts/check_phase2b.py --verbose
    python scripts/check_phase2b.py --no-color
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

STEPS = [
    ("rust workspace tests", ["cargo", "test", "--workspace"]),
    (
        "edge properties",
        [
            "cargo",
            "test",
            "-p",
            "tar-edge-c3",
            "--test",
            "properties",
        ],
    ),
    (
        "edge riscv32imc check",
        [
            "cargo",
            "check",
            "-p",
            "tar-edge-c3",
            "--target",
            "riscv32imc-unknown-none-elf",
        ],
    ),
    (
        "tnr/tnm experiments",
        [
            sys.executable,
            "-m",
            "unittest",
            "discover",
            "-s",
            "experiments/tnr_tnm/tests",
        ],
    ),
]

EXAMPLES = """Examples:
  python scripts/check_phase2b.py
  python scripts/check_phase2b.py --verbose
  python scripts/check_phase2b.py --no-color
"""


def use_color(no_color: bool = False) -> bool:
    """ANSI color only on a real terminal (or FORCE_COLOR=1); NO_COLOR always wins."""
    if no_color or "NO_COLOR" in os.environ:
        return False
    if os.environ.get("FORCE_COLOR", "") not in ("", "0"):
        return True
    if os.environ.get("TERM") == "dumb":
        return False
    return bool(sys.stdout.isatty())


def _paint(text: str, code: str, color: bool) -> str:
    return f"\x1b[{code}m{text}\x1b[0m" if color else text


def run_step(name: str, cmd: list[str], verbose: bool) -> tuple[bool, str, float]:
    started = time.perf_counter()
    try:
        proc = subprocess.run(
            cmd,
            cwd=ROOT,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
    except FileNotFoundError:
        elapsed = time.perf_counter() - started
        detail = (
            f"    '{cmd[0]}' was not found on PATH\n"
            "    fix: install the missing tool and reopen the terminal, "
            "then rerun `python scripts/check_phase2b.py --verbose`"
        )
        return False, detail, elapsed
    except OSError as exc:
        elapsed = time.perf_counter() - started
        detail = (
            f"    could not start '{cmd[0]}': {exc}\n"
            "    fix: check that the command is runnable, "
            "then rerun `python scripts/check_phase2b.py --verbose`"
        )
        return False, detail, elapsed
    elapsed = time.perf_counter() - started
    output = proc.stdout or ""
    if verbose:
        print(output, end="" if output.endswith("\n") else "\n")
    passed = proc.returncode == 0
    detail = ""
    if not passed:
        tail = [line for line in output.splitlines() if line.strip()][-12:]
        detail = "\n".join(f"    {line}" for line in tail)
    return passed, detail, elapsed


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run every Phase 2B check and print a one-line result per step.",
        epilog=EXAMPLES,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--verbose", action="store_true", help="stream each step's full output")
    parser.add_argument(
        "--no-color",
        action="store_true",
        help="plain text even on a terminal (NO_COLOR=1 also disables color)",
    )
    args = parser.parse_args(argv)
    color = use_color(args.no_color)

    print(_paint("Phase 2B checks", "1", color))
    print("  Rust workspace tests, edge properties, RISC-V check, Python tests")
    print()
    has_experiments = (ROOT / "experiments" / "tnr_tnm" / "tests").is_dir()
    steps = list(STEPS) if has_experiments else list(STEPS[:3])
    skipped = len(STEPS) - len(steps)
    failed = 0
    for index, (name, cmd) in enumerate(steps, start=1):
        ok, detail, elapsed = run_step(name, cmd, args.verbose)
        status = _paint("pass", "32", color) if ok else _paint("FAIL", "1;31", color)
        counter = _paint(f"[{index}/{len(steps)}]", "2", color)
        elapsed_text = _paint(f"{elapsed:5.1f}s", "2", color)
        print(f"  {counter} {status:<4}  {name:<26}  {elapsed_text}")
        if not ok:
            failed += 1
            print("    last output:")
            print(detail)
            print(
                "    next: fix the first error above, then rerun "
                "`python scripts/check_phase2b.py --verbose`"
            )
    if skipped:
        skip_tag = _paint("[skip]", "33", color)
        print(
            f"  {skip_tag}  {'tnr/tnm experiments':<26}  "
            "folder experiments/tnr_tnm/tests tidak ada (repo experiments terpisah)"
        )
    print()
    if failed:
        print(_paint(f"Result: {failed} of {len(steps)} checks failed", "1;31", color))
    elif skipped:
        print(
            _paint(
                f"Result: {len(steps)} of {len(steps)} checks passed "
                f"({skipped} skipped: experiments repo not present)",
                "1;33",
                color,
            )
        )
    else:
        print(_paint(f"Result: {len(steps)} of {len(steps)} checks passed", "1;32", color))
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
