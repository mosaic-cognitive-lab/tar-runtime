#!/usr/bin/env python3
"""Directly verify ESP32-C3 RTC-wake UART on COM3 without an open-time reset.

Why this exists
---------------
Opening COM3 with normal DTR/RTS handling sends USB_UART_CHIP_RESET and the
board cold-boots, so the post-wake UART trace is never seen. This script opens
the port with DTR_CONTROL_DISABLE / RTS_CONTROL_DISABLE via Win32 CreateFile +
SetCommState (no control-line transition), reads through the deep-sleep USB
drop, reopens the port with the same settings when it re-enumerates, and
captures the firmware's wake heartbeats directly from the physical board.

The firmware (crates/tar-edge-c3/src/bin/firmware.rs) deliberately prints 25
heartbeats after an RTC-timer wake so the wake branch stays observable after
USB-Serial-JTAG re-enumeration. Those heartbeats are the direct evidence.

Usage (Windows, board on COM3, espflash + ELF already built):
    python scripts/verify_com3_wake.py
    python scripts/verify_com3_wake.py --elf <path> --port COM3 --seconds 16
    python scripts/verify_com3_wake.py --skip-flash   # only if a wake cycle is already in flight

A fresh flash is normally required: it starts a new cold-boot -> SleepUntil ->
deep-sleep -> RTC-wake cycle. Re-running with --skip-flash after the board has
gone idle correctly FAILS (there is no wake heartbeat to capture).

Exit 0 = PASS (wake heartbeat captured on hardware), 1 = FAIL.
Raw UART is always written to --evidence, even on failure.
"""

from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as wintypes
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ELF = ROOT / "target/riscv32imc-unknown-none-elf/release/tar-edge-c3"
DEFAULT_EVIDENCE = (
    ROOT / "crates/tar-edge-c3/evidence/edge-phase3b-hw-c3-wake-uart.txt"
)

GENERIC_READ = 0x80000000
OPEN_EXISTING = 3
INVALID_HANDLE = -1


class DCB(ctypes.Structure):
    _fields_ = [
        ("DCBlength", wintypes.DWORD),
        ("BaudRate", wintypes.DWORD),
        ("fBinary", wintypes.DWORD, 1),
        ("fParity", wintypes.DWORD, 1),
        ("fOutxCtsFlow", wintypes.DWORD, 1),
        ("fOutxDsrFlow", wintypes.DWORD, 1),
        ("fDtrControl", wintypes.DWORD, 2),
        ("fDsrSensitivity", wintypes.DWORD, 1),
        ("fTXContinueOnXoff", wintypes.DWORD, 1),
        ("fOutX", wintypes.DWORD, 1),
        ("fInX", wintypes.DWORD, 1),
        ("fErrorChar", wintypes.DWORD, 1),
        ("fNull", wintypes.DWORD, 1),
        ("fRtsControl", wintypes.DWORD, 2),
        ("fAbortOnError", wintypes.DWORD, 1),
        ("fDummy2", wintypes.DWORD, 17),
        ("wReserved", wintypes.WORD),
        ("XonLim", wintypes.WORD),
        ("XoffLim", wintypes.WORD),
        ("ByteSize", wintypes.BYTE),
        ("Parity", wintypes.BYTE),
        ("StopBits", wintypes.BYTE),
        ("XonChar", ctypes.c_char),
        ("XoffChar", ctypes.c_char),
        ("ErrorChar", ctypes.c_char),
        ("EofChar", ctypes.c_char),
        ("EvtChar", ctypes.c_char),
        ("wReserved1", wintypes.WORD),
    ]


class CommTimeouts(ctypes.Structure):
    _fields_ = [
        ("ReadIntervalTimeout", wintypes.DWORD),
        ("ReadTotalTimeoutMultiplier", wintypes.DWORD),
        ("ReadTotalTimeoutConstant", wintypes.DWORD),
        ("WriteTotalTimeoutMultiplier", wintypes.DWORD),
        ("WriteTotalTimeoutConstant", wintypes.DWORD),
    ]


def port_present(port: str) -> bool:
    """Check COM port existence without opening it (no control-line change)."""
    try:
        from serial.tools import list_ports

        return any(p.device == port for p in list_ports.comports())
    except Exception:
        import winreg

        try:
            key = winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DEVICEMAP\SERIALCOMM"
            )
            values = []
            i = 0
            while True:
                try:
                    values.append(winreg.EnumValue(key, i)[1])
                    i += 1
                except OSError:
                    break
            return port in values
        except OSError:
            return False


def open_without_reset(kernel32, port: str):
    """Open COMx with DTR and RTS disabled so the board is not reset."""
    handle = kernel32.CreateFileW(
        f"\\\\.\\{port}", GENERIC_READ, 0, None, OPEN_EXISTING, 0, None
    )
    if handle == INVALID_HANDLE:
        return None
    dcb = DCB()
    dcb.DCBlength = ctypes.sizeof(DCB)
    dcb.BaudRate = 115200
    dcb.fBinary = 1
    dcb.fDtrControl = 0  # DTR_CONTROL_DISABLE
    dcb.fRtsControl = 0  # RTS_CONTROL_DISABLE
    dcb.ByteSize = 8
    dcb.Parity = 0
    dcb.StopBits = 0
    if not kernel32.SetCommState(handle, ctypes.byref(dcb)):
        kernel32.CloseHandle(handle)
        return None
    timeouts = CommTimeouts()
    timeouts.ReadIntervalTimeout = 10
    timeouts.ReadTotalTimeoutConstant = 200
    kernel32.SetCommTimeouts(handle, ctypes.byref(timeouts))
    return handle


def read_stream(kernel32, port: str, seconds: float) -> tuple[bytes, int, bool]:
    """Read through USB drop/re-enumeration; reopen with no-reset settings."""
    data = bytearray()
    buf = ctypes.create_string_buffer(2048)
    read = wintypes.DWORD()
    handle = open_without_reset(kernel32, port)
    if handle is None:
        raise RuntimeError(f"cannot open {port} without reset")
    print(f"[open] {port} DTR/RTS disabled (no reset)", flush=True)
    reopened = 0
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if handle is not None:
            ok = kernel32.ReadFile(handle, buf, 2048, ctypes.byref(read), None)
            if ok and read.value:
                chunk = buf.raw[: read.value]
                data.extend(chunk)
                sys.stdout.write(chunk.decode("utf-8", "replace"))
                sys.stdout.flush()
            elif not ok:
                kernel32.CloseHandle(handle)
                handle = None
                print("[usb-drop] deep sleep; port closed", flush=True)
        else:
            if port_present(port):
                handle = open_without_reset(kernel32, port)
                reopened += 1
                print(f"[usb-wake] port re-enumerated; reopen #{reopened}", flush=True)
            else:
                time.sleep(0.05)
    if handle is not None:
        kernel32.CloseHandle(handle)
    return bytes(data), reopened, True


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elf", type=Path, default=DEFAULT_ELF)
    parser.add_argument("--port", default="COM3")
    parser.add_argument("--seconds", type=float, default=16.0)
    parser.add_argument("--evidence", type=Path, default=DEFAULT_EVIDENCE)
    parser.add_argument("--skip-flash", action="store_true")
    args = parser.parse_args()

    if sys.platform != "win32":
        print("FAIL: this hardware check requires Windows (Win32 serial API)")
        return 1

    kernel32 = ctypes.windll.kernel32
    if not args.skip_flash:
        if not args.elf.is_file():
            print(f"FAIL: ELF not found: {args.elf}")
            return 1
        cmd = [
            "espflash",
            "flash",
            "--port",
            args.port,
            "--chip",
            "esp32c3",
            "--non-interactive",
            str(args.elf),
        ]
        print("[flash]", " ".join(cmd), flush=True)
        flashed = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
        print(flashed.stdout.strip(), flush=True)
        if flashed.returncode != 0:
            print("FAIL: espflash flash failed", flush=True)
            print(flashed.stderr.strip(), flush=True)
            return 1

    raw, reopened, _ = read_stream(kernel32, args.port, args.seconds)
    text = raw.decode("utf-8", "replace")

    markers = {
        "heartbeat": "wake heartbeat" in text,
        "heartbeat_25": "wake heartbeat 25/25" in text,
        "idle_after_wake": "idle after wake" in text,
        "usb_reopened": reopened >= 1,
    }
    passed = all(markers.values())

    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    report = (
        "DIRECT HARDWARE VERIFICATION - ESP32-C3 RTC wake via UART (COM3)\n"
        f"Generated: {time.strftime('%Y-%m-%d %H:%M:%S')}\n"
        f"ELF: {args.elf}\n"
        f"Method: Win32 CreateFile + DTR/RTS disabled; read through deep-sleep "
        f"USB drop and re-enumeration (no open-time reset).\n"
        f"Reopens after USB drop: {reopened}\n"
        f"Markers: {markers}\n"
        f"Result: {'PASS' if passed else 'FAIL'}\n\n"
        "--- raw UART ---\n"
        f"{text}\n"
    )
    args.evidence.write_text(report, encoding="utf-8")
    print(f"[evidence] {args.evidence}", flush=True)
    print(f"[result] {'PASS' if passed else 'FAIL'} markers={markers}", flush=True)
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
