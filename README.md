# TAR Runtime - `tar-core`, `tar-wire`, `tar-store-host`, `tar-edge-c3`

Workspace Rust untuk implementasi **TAR-0** (*Tiny Agent Runtime*) dan edge AI Fase 2B (ESP32-C3). Dokumen arsitektur, keputusan desain, roadmap, status, dan review ada di repo [`mosaic-cognitive-lab/ecosystem`](https://github.com/mosaic-cognitive-lab/ecosystem); eksperimen memori PC `TNR`/`TNM` ada di repo [`mosaic-cognitive-lab/experiments`](https://github.com/mosaic-cognitive-lab/experiments).

> **Status: Fase 2B selesai (2026-12-20), Fase 3A kontrol inti diimplementasi.** Ringkasan hasil: [docs/STATUS-PHASE-2B.md](https://github.com/mosaic-cognitive-lab/ecosystem/blob/main/docs/STATUS-PHASE-2B.md). Desain Fase 3A: [docs/PHASE-3A-CONTROL-CORE.md](https://github.com/mosaic-cognitive-lab/ecosystem/blob/main/docs/PHASE-3A-CONTROL-CORE.md). Self-review Fase 2B: [docs/REVIEW-PHASE-2B.md](https://github.com/mosaic-cognitive-lab/ecosystem/blob/main/docs/REVIEW-PHASE-2B.md) - status review **UNREVIEWED** karena tidak ada model/judge kedua yang meninjau run ini.

## Isi Workspace

| Path | Isi | Tes |
| :--- | :--- | ---: |
| [`crates/tar-core`](crates/tar-core) | Inti TAR-0: `#![no_std]`, zero-heap, `#![forbid(unsafe_code)]`. | 7 |
| [`crates/tar-wire`](crates/tar-wire) | Codec biner `TCMP` v0.1 + CRC32 IEEE 802.3, `#![no_std]`, zero-heap. | 4 |
| [`crates/tar-store-host`](crates/tar-store-host) | `WalStore` append-only biner + CRC32 untuk profil Host: pemulihan *tail-truncation*, restart, kompaksi. | 3 |
| [`crates/tar-edge-c3`](crates/tar-edge-c3) | Library `#![no_std]` TRS threshold/hysteresis, alert TCMP `0x0101`, `SleepUntil`, perencana deep sleep + firmware ESP32-C3 (`esp-hal 1.2.3`) di balik feature `firmware`. Lihat [README crate](crates/tar-edge-c3/README.md). | 14 + 6 properti |
| [`crates/tar-control`](crates/tar-control) | Kontrol inti Fase 3 `#![no_std]`, zero-heap: `TCK` policy immutable + registry modul + routing jalur kognisi, `TGM` goal manager, `TMR` katalog spesialis, dan `ControlPlane` terintegrasi. | 25 |
| [`crates/tar-edge-c3/evidence`](crates/tar-edge-c3/evidence) | Bukti mentah: trace ESP-EMU v1.5.0, screenshot boot/wake, serial board COM3, re-enumerasi USB. | - |
| [`verify/`](verify/README.md) | Ledger properti `100x` (9 `holds`, 2 retired, 8 file waived), edit cacat, output mutasi, dan run gagal. | - |
| [`scripts/check_phase2b.py`](scripts/check_phase2b.py) | Cek cepat: tes workspace, properti edge, cek RISC-V, dan tes Python bila repo `experiments` ada di sebelahnya. | - |
| [`scripts/render_demo.py`](scripts/render_demo.py), [`demo.html`](demo.html) | Halaman demo host yang dirender dari stdout nyata `edge_demo`. | - |

## Mulai Cepat

Toolchain yang diuji: `rustc`/`cargo 1.100.1`, target `riscv32imc-unknown-none-elf` (untuk cek library MCU), Python 3 untuk skrip cek. Dependensi firmware dipin di `Cargo.toml`: `esp-hal =1.2.3` (`1.3.0` gagal linker saat pengujian), `esp-println 0.18.0`, `esp-backtrace 0.20.0`, `esp-bootloader-esp-idf 0.6.0`.

```powershell
# Semua tes host (70 tes: 61 baseline + 9 konformasi Phase 3C)
cargo test --workspace

# Kontrol inti Fase 3 saja (25 tes)
cargo test -p tar-control

# Cek library MCU tanpa hardware
cargo check -p tar-control --target riscv32imc-unknown-none-elf
cargo check -p tar-edge-c3 --target riscv32imc-unknown-none-elf

# Demo host: trace TRS, 2 alert TCMP, SleepUntil lintas restart
cargo run -q -p tar-edge-c3 --example edge_demo

# Cek cepat Fase 2B (3/3 di repo ini; langkah Python di-skip bila experiments tidak ada)
python scripts/check_phase2b.py

# Ledger properti (--root . agar tidak tertutup marker .100x folder induk)
100x verify status --root .

# Render ulang demo.html dari stdout nyata
python scripts/render_demo.py
```

Build firmware ESP32-C3 dan perintah flash ada di [README `crates/tar-edge-c3`](crates/tar-edge-c3/README.md). Berkas `.bin` hasil build diabaikan git.

## Hasil Verifikasi (2026-12-21)

- `cargo test --workspace`: **70 tes lulus**, 0 gagal (34 Fase 2B + 27 `tar-control` baseline + 8 konformasi TGM + 1 `add_subgoal` Done-parent; rincian: [PHASE-3C-CONFORMANCE-EVIDENCE.md](crates/tar-control/PHASE-3C-CONFORMANCE-EVIDENCE.md)).
- `cargo check -p tar-control --target riscv32imc-unknown-none-elf`: lulus.
- `cargo check -p tar-edge-c3 --target riscv32imc-unknown-none-elf`: lulus.
- `python scripts/check_phase2b.py`: **3/3 lulus** di repo ini (langkah `tnr/tnm experiments` ditandai `[skip]` karena repo `experiments` terpisah); di monorepo kerja lengkap 4/4.
- `verify/ledger.tsv`: **9 aturan `holds`** (6 properti exhaustive Rust Fase 2B + 3 properti exhaustive `tar-control` Fase 3A). Dua baris Python Fase 2B **retired** karena kodenya pindah ke repo `experiments`; **8 file waived**. Setiap aturan baru membunuh **1 dari 1** cacat tertanam (100%). Lihat [`verify/README.md`](verify/README.md).
- Bukti emulator: ESP-EMU v1.5.0 chip `esp32c3` - banner, 10 sampel, 2 frame TCMP 88 byte dengan decode, `SleepUntil`, `rst:0x5 (DSLEEP)`, `rtc_ms=1535`, `wake_cause_timer=true`, marker RTC `0x54415245`, `wake_at_utc_ms=1700000002000` ([`edge-trace-full.txt`](crates/tar-edge-c3/evidence/edge-trace-full.txt)).
- Bukti board fisik COM3: cold-boot trace lengkap + 2 alert + `SLEEP_UNTIL` ([`com3-serial.txt`](crates/tar-edge-c3/evidence/com3-serial.txt)); deep sleep dibuktikan oleh COM3 hilang lalu terenumerasi kembali ([`com3-pnp-wake.txt`](crates/tar-edge-c3/evidence/com3-pnp-wake.txt)).
- `demo.html`: matriks final 15 viewport, 0 broken / 0 weak / 0 info.

## Batas Jujur

- Review Fase 2B adalah **self-review tertulis**, bukan penilaian model kedua.
- Teks UART wake di board fisik COM3 belum tertangkap karena membuka port mengirim `USB_UART_CHIP_RESET` (board cold-boot ulang); urutan wake dibuktikan di emulator dan transisi USB PnP.
- Belum ada Wi-Fi/MQTT, belum ada `tar-store-flash`, dan feed sensor di firmware masih sintetis.
- `cargo fmt --check`/clippy workspace masih menandai isu format lama di crate lain dan `unnecessary_map_or` di `tar-core/src/in_memory.rs:199`; `tar-edge-c3` sendiri terformat dan tanpa warning. `tar-core` sengaja tidak diubah.
- Property suite memakai 2 seed; runner eksperimen memakai seed `0..4`.

## Lisensi

Apache License 2.0 - lihat [`LICENSE`](LICENSE).
