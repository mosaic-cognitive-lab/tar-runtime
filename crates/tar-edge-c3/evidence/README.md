# tar-edge-c3 evidence index

Raw trace artifacts for the ESP32-C3 edge profile. This folder contains
evidence only, no production code. Artifact bodies are immutable: the
supersession notes were added as top-of-file headers only, and no
original line was deleted or rewritten.

## Evidence tiers

- **Emulator Verified** - produced by ESP-EMU v1.5.0 (the vendor
  emulator). Runtime figures printed there (MIPS 19.4-26.3, peak ~50;
  UART 4.9-10.2 KiB; emulated time ~0.8-2.5 s) are emulator/vendor
  observations of the emulated core. They are **not** MOSAIC
  measurements on real silicon.
- **Physical Hardware Verified** - produced on one real ESP32-C3 board
  on COM3 (chip rev v0.4, 40 MHz, 4 MB flash, MAC 9c:13:9e:74:89:cc).
  These are the MOSAIC measurements on hardware, scoped to that single
  board only.

## Artifacts

| Artifact | Tier | Date | Repo commit (SHA) | Status |
| --- | --- | --- | --- | --- |
| `edge-trace-full.txt` | Emulator Verified | 2026-12-20 | `b54454c` | SUPERSEDED / HISTORICAL |
| `edge-phase3b-riscv-c3-uart.txt` | Emulator Verified | 2026-12-21 | `fa1e937` (firmware build `1e4ebaa5`) | SUPERSEDED / HISTORICAL |
| `edge-phase3b-hw-c3-com3.txt` | Physical Hardware Verified | 2026-12-21 | `b647a32` | LATEST HARDWARE EVIDENCE - cold boot, 2 TCMP alerts, SleepUntil |
| `edge-phase3b-hw-c3-wake-uart.txt` | Physical Hardware Verified | 2026-12-21 | `1617466` | LATEST HARDWARE EVIDENCE - direct RTC-wake UART |

## Supersession chain

```
edge-trace-full.txt (Emulator Verified, 2026-12-20, b54454c)
        \
edge-phase3b-riscv-c3-uart.txt (Emulator Verified, 2026-12-21, fa1e937)
        |   emulator caveat: physical testing was a separate, unfinished task
        |
        +--> edge-phase3b-hw-c3-com3.txt (Physical Hardware Verified, b647a32)
        |        cold boot + 2 TCMP alert frames + SleepUntil arming;
        |        RTC wake seen via USB drop / re-enumeration
        |
        +--> edge-phase3b-hw-c3-wake-uart.txt (Physical Hardware Verified, 1617466)
                 direct RTC-wake UART heartbeat via a no-reset reader on COM3
```

The two emulator artifacts remain valid as emulator evidence at their
revision. The physical-board artifacts supersede only the specific
"wake not captured on hardware / physical testing unfinished" caveat;
the emulator observations themselves are not rewritten.

## Measurement provenance

- Emulator MIPS/UART/time numbers are vendor/emulator statistics and are
  not reported as MOSAIC hardware results.
- MOSAIC hardware measurements (TRS samples, TCMP 88-byte alert frames,
  SleepUntil marker `0x54415245`, RTC wake) come only from the two
  `edge-phase3b-hw-c3-*` artifacts, on the single COM3 board.
- No claim is made for any board other than the one documented in those
  two artifacts.
