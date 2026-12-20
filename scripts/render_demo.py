#!/usr/bin/env python3
"""Render demo.html from the real output of the host edge demo.

The command above the output block is the command that produced it; the output
text is captured from the process, never typed by hand. Line highlighting is
derived from the captured text, so the visible words stay identical.

Usage (from repo root):
    python scripts/render_demo.py
    python scripts/render_demo.py --out demo.html
"""

from __future__ import annotations

import argparse
import html
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEMO_CMD = ["cargo", "run", "-q", "-p", "tar-edge-c3", "--example", "edge_demo"]

TEMPLATE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>TAR-EDGE-C3 host demo</title>
<style>
  :root {
    --ink: #e8eef7;
    --muted: #9fb0c7;
    --paper: #0b1220;
    --card: #111b2e;
    --line: #22314b;
    --amber: #f6b24a;
    --teal: #5eead4;
  }
  * { box-sizing: border-box; }
  html, body { margin: 0; min-height: 100%; }
  body {
    background:
      radial-gradient(900px 500px at 15% -10%, rgba(94, 234, 212, 0.16), transparent 62%),
      radial-gradient(700px 460px at 95% 8%, rgba(246, 178, 74, 0.14), transparent 64%),
      var(--paper);
    color: var(--ink);
    font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
    line-height: 1.5;
    padding: clamp(12px, 2.2vw, 28px) clamp(14px, 4vw, 40px);
  }
  main { max-width: 1040px; margin: 0 auto; }
  .eyebrow {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    color: var(--teal);
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    margin: 0 0 8px;
  }
  .dot { width: 9px; height: 9px; border-radius: 50%; background: var(--teal); box-shadow: 0 0 0 4px rgba(94,234,212,0.14); }
  h1 {
    font-size: clamp(26px, 4vw, 44px);
    line-height: 1.05;
    letter-spacing: -0.025em;
    margin: 0 0 8px;
    font-weight: 800;
  }
  .sub { color: var(--muted); font-size: clamp(14px, 1.6vw, 17px); line-height: 1.42; margin: 0 0 16px; max-width: 68ch; }
  .cmd {
    display: block;
    background: #0a1322;
    border: 1px solid var(--line);
    border-left: 4px solid var(--amber);
    border-radius: 12px 12px 0 0;
    padding: 10px 14px;
    color: var(--amber);
    font-family: "Cascadia Mono", "JetBrains Mono", Consolas, "Courier New", monospace;
    font-size: clamp(12px, 1.25vw, 13.5px);
    overflow-wrap: anywhere;
  }
  .cmd .prompt { color: var(--muted); user-select: none; }
  pre {
    margin: 0;
    background: var(--card);
    border: 1px solid var(--line);
    border-top: 0;
    border-radius: 0 0 12px 12px;
    padding: clamp(10px, 1.6vw, 16px) clamp(14px, 2vw, 20px);
    color: var(--ink);
    font-family: "Cascadia Mono", "JetBrains Mono", Consolas, "Courier New", monospace;
    font-size: clamp(12px, 1.12vw, 13px);
    line-height: 1.36;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    tab-size: 2;
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.35);
  }
  pre .line-head { color: var(--teal); font-weight: 700; }
  pre .line-result { color: var(--teal); font-weight: 700; }
  pre .line-alert { color: var(--amber); }
  pre .tag-alert { color: var(--amber); font-weight: 700; }
  .foot { color: var(--muted); font-size: 13px; margin-top: 10px; }
  .foot strong { color: var(--ink); font-weight: 600; }
</style>
</head>
<body>
<main>
  <p class="eyebrow"><span class="dot"></span>Phase 2B &middot; ESP32-C3 &middot; host proof</p>
  <h1>TAR-EDGE-C3 in one command</h1>
  <p class="sub">Replays the firmware's 10-sample TRS trace and encodes two TCMP alert frames. Shows a durable SleepUntil timer recovered after a restart.</p>
  <code class="cmd"><span class="prompt">$ </span>%%COMMAND%%</code>
  <pre>%%OUTPUT%%</pre>
  <p class="foot"><strong>Same trace as the firmware.</strong> Captured from this command's real stdout by <code>scripts/render_demo.py</code>.</p>
</main>
</body>
</html>
"""

EXAMPLES = """Examples:
  python scripts/render_demo.py
  python scripts/render_demo.py --out demo.html
"""


def render_output(output: str) -> str:
    """Escape the real stdout and highlight step, alert and result lines."""
    rendered = []
    for line in output.splitlines():
        text = html.escape(line)
        if re.match(r"^\[\d/\d\]", line):
            text = f'<span class="line-head">{text}</span>'
        elif line.startswith("Result:"):
            text = f'<span class="line-result">{text}</span>'
        else:
            text = re.sub(r"\[ALERT \d+\]", lambda m: f'<span class="tag-alert">{m.group(0)}</span>', text)
            if re.match(r"^\s+alert \d+:", line):
                text = f'<span class="line-alert">{text}</span>'
        rendered.append(text)
    return "\n".join(rendered)


def render(command: str, output: str) -> str:
    return TEMPLATE.replace("%%COMMAND%%", html.escape(command)).replace(
        "%%OUTPUT%%", render_output(output)
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the host edge demo and write its real output into demo.html.",
        epilog=EXAMPLES,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--out", type=Path, default=ROOT / "demo.html", help="HTML output path (default: demo.html)"
    )
    args = parser.parse_args(argv)

    try:
        proc = subprocess.run(
            DEMO_CMD,
            cwd=ROOT,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
    except FileNotFoundError:
        sys.stderr.write(
            "error: 'cargo' was not found on PATH\n"
            "fix: install Rust 1.100.1 and reopen the terminal, then rerun "
            "`python scripts/render_demo.py`\n"
        )
        return 2
    if proc.returncode != 0:
        sys.stderr.write("error: demo command failed\n")
        sys.stderr.write(proc.stderr or proc.stdout)
        sys.stderr.write(
            "\nfix: resolve the error above (run `cargo test --workspace` for the failing code), "
            "then rerun `python scripts/render_demo.py`\n"
        )
        return 1
    output = proc.stdout.rstrip()
    if not output.strip():
        sys.stderr.write(
            "error: demo command printed nothing\n"
            "fix: check `cargo run -q -p tar-edge-c3 --example edge_demo`, "
            "then rerun `python scripts/render_demo.py`\n"
        )
        return 1
    page = render(" ".join(DEMO_CMD), output)
    try:
        args.out.write_text(page, encoding="utf-8")
    except OSError as exc:
        sys.stderr.write(
            f"error: cannot write {args.out}: {exc}\n"
            "fix: pass a writable path with --out <file>, or create the parent folder first\n"
        )
        return 2
    print(f"Wrote {args.out} from real output of: {' '.join(DEMO_CMD)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
