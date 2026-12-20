# tar-edge-c3

## Lihat dalam 10 detik

```powershell
cargo run -q -p tar-edge-c3 --example edge_demo
```

Output nyata (sama persis dengan yang dicetak perintah di atas):

```text
TAR-EDGE-C3 host demo (same trace as firmware, no hardware needed)

[1/3] TRS reflex trace
  config : threshold=3000 cd, hysteresis=200 cd, release=2800 cd
  trace  : 2200 Normal | 2850 Normal | 3040 Alerted [ALERT 1] | 3500 Alerted | 3400 Alerted | 2900 Alerted | 2810 Alerted | 2600 Normal | 3000 Alerted [ALERT 2] | 3100 Alerted
  alert 1 frame 88 bytes
    hex   : 54434d500103020001000000000000000000000000000000d06fe5cf8b010000010000000000000001000100
            01000000000000000000000000000000000000008813000001010c000100e00bb80bc80001000000c67834c1
    decode: kind=Event payload_type=0x0101 msg_id=1 ts_ms=1700000002000 consumed=88 crc=ok
    fields: sample=3040 cd threshold=3000 cd hysteresis=200 cd seq=1
  alert 2 frame 88 bytes
    hex   : 54434d5001030200020000000000000000000000000000004087e5cf8b010000010000000000000001000100
            01000000000000000000000000000000000000008813000001010c000100b80bb80bc800020000006933af0b
    decode: kind=Event payload_type=0x0101 msg_id=2 ts_ms=1700000008000 consumed=88 crc=ok
    fields: sample=3000 cd threshold=3000 cd hysteresis=200 cd seq=2
  summary: samples=10 alerts=2 final_state=Alerted

[2/3] SleepUntil plan
  pump   : dispatches=1 timers_materialized=0 idle=true
  agent  : lifecycle=Sleeping samples=1 alerts=1 state_rev=1 wake_at_utc_ms=1700000002000
  plan   : DeepSleep wake_at_utc_ms=1700000002000
  request: timer_id=0x4544474500000001 wake_at_utc_ms=1700000002000
  guard  : wake_at<=now rejected=true

[3/3] Restart recovery
  reload : lifecycle=Sleeping alerts=1 wake_at_utc_ms=1700000002000
  before : timers_materialized=0 dispatches=0 idle=true
  at due : timers_materialized=1 dispatches=1 lifecycle=Enabled wake_at_utc_ms=none alerts=1

Result: 2 alerts, 2 TCMP frames decoded (88 bytes each), SleepUntil wake_at_utc_ms=1700000002000 materialized after restart
```

TAR Edge profile A untuk ESP32-C3: loop refleks `TRS` (threshold + hysteresis),
frame alert `TCMP` tervalidasi CRC32, runtime `SleepUntil` di atas `tar-core`,
dan perencana deep sleep RTC.

Crate ini modular:

- **Library host-testable** (`src/{trs,alert,sleep,runtime,trace}.rs`):
  `#![no_std]`, zero-heap, `#![forbid(unsafe_code)]`, hanya bergantung pada
  `tar-core` dan `tar-wire`.
- **Firmware** (`src/bin/firmware.rs`, di balik feature `firmware`): `esp-hal
  1.2.3` untuk ESP32-C3 (RV32IMC), `esp-println` via UART, `esp-backtrace`, dan
  `esp-bootloader-esp-idf`.

## Apa yang dibuktikan

| Bukti | Cara | Hasil |
|---|---|---|
| Logika TRS/TCMP/SleepUntil | `cargo test -p tar-edge-c3` (14 tes) | lulus di host |
| Properti (state/transition/pre/dst/invariant/liveness) | `cargo test -p tar-edge-c3 --test properties` | lulus; ledger di `verify/ledger.tsv` |
| Boot + trace di emulator | ESP-EMU v1.5.0 (`http://localhost:8001`), page `esp32c3`, chip `esp32c3` | banner, 10 sampel, 2 alert TCMP (hex 88 byte + decode), `SleepUntil`, RTC deep sleep wake `rst:0x5 (DSLEEP)`, marker RTC `0x54415245` pulih, `wake_at_utc_ms=1700000002000` |
| Board fisik COM3 | `espflash flash --port COM3 --chip esp32c3` | cold-boot trace lengkap (2 alert + `SLEEP_UNTIL`); deep-sleep wake dibuktikan lewat COM3 USB hilang 500 ms lalu muncul lagi 2283 ms dan tetap terenumerasi (marker RTC bertahan, cabang wake berjalan) |
| UART wake di board fisik | belum tertangkap | membuka COM3 mengirim `USB_UART_CHIP_RESET` (rst 0x15) sehingga board cold-boot ulang; log board hanya memuat cold boot |

Bukti mentah ikut repo di [`evidence/`](evidence/):
[`edge-trace-full.txt`](evidence/edge-trace-full.txt),
[`edge-trace-wake.png`](evidence/edge-trace-wake.png),
[`edge-cold-boot-top.png`](evidence/edge-cold-boot-top.png),
[`edge-wake-bottom.png`](evidence/edge-wake-bottom.png),
[`com3-serial.txt`](evidence/com3-serial.txt),
[`com3-reopen.txt`](evidence/com3-reopen.txt), dan
[`com3-pnp-wake.txt`](evidence/com3-pnp-wake.txt). Ringkasan hasil dan review
Fase 2B: [docs/STATUS-PHASE-2B.md](https://github.com/mosaic-cognitive-lab/ecosystem/blob/main/docs/STATUS-PHASE-2B.md)
dan [docs/REVIEW-PHASE-2B.md](https://github.com/mosaic-cognitive-lab/ecosystem/blob/main/docs/REVIEW-PHASE-2B.md).

## Perintah

```powershell
# Demo host satu perintah (tanpa emulator/board): trace TRS, 2 alert TCMP, SleepUntil lintas restart
cargo run -p tar-edge-c3 --example edge_demo

# Tes host (library + properti)
cargo test -p tar-edge-c3

# Cek target MCU (library no_std)
cargo check -p tar-edge-c3 --target riscv32imc-unknown-none-elf

# Build firmware + gambar flash gabungan 4 MB
powershell.exe -NoProfile -ExecutionPolicy Bypass -File crates/tar-edge-c3/scripts/build-image.ps1
# hasil: crates/tar-edge-c3/firmware/tar-edge-c3-merged.bin (4,194,304 byte)

# Emulator: buka http://localhost:8001, pilih chip ESP32-C3, upload merged .bin, Run.
# Board fisik:
espflash flash --port COM3 --chip esp32c3 --non-interactive target/riscv32imc-unknown-none-elf/release/tar-edge-c3
```

Output `edge_demo` berwarna hanya di terminal: `NO_COLOR=1` mematikan warna,
`FORCE_COLOR=1` memaksa warna, dan `-- --no-color` memaksa teks polos. Saat
output di-pipe/di-redirect selalu polos. `cargo run -q -p tar-edge-c3 --example
edge_demo -- --help` menampilkan opsi dan contoh.

Script build membuat direktori `firmware/` bila belum ada. File `.bin` hasil
generate dan ELF tidak di-commit.

## Perilaku firmware

Sampel sintetis deterministik (centi-derajat):

```
2200, 2850, 3040, 3500, 3400, 2900, 2810, 2600, 3000, 3100
```

Konfigurasi TRS: `threshold=3000 cd`, `hysteresis=200 cd`, release `2800 cd`.
Crossing `Normal -> Alerted` terjadi tepat saat `sample >= threshold`; state
baru kembali `Normal` saat `sample <= threshold - hysteresis`, sehingga band
`(2800, 3000)` tidak chatter. Trace menghasilkan dua alert (`seq=1` pada 3040,
`seq=2` pada 3000), keduanya di-encode menjadi frame TCMP `Event` 88 byte
(header 72 + payload 12 + CRC32 4) dan di-decode ulang di firmware.

Runtime: satu sampel panas (3040) di-enqueue sebagai event `Input` ke
`tar-core`, executor menghasilkan `SleepUntil { wake_at = now + 2000 ms }`,
scheduler menyimpan timer durabel dan state agen `Sleeping`. `plan_sleep`
memilih `DeepSleep` pada deadline paling awal; `validate_wake_at` menolak
`wake_at <= now`. Firmware menyimpan marker + deadline 64-bit di RTC fast RAM
(`#[esp_hal::ram(unstable(rtc_fast, persistent))]`), meng-arm RTC wake timer
1500 ms, lalu `sleep_deep`. Boot berikutnya membaca marker, melaporkan
`wake: RTC timer (SleepUntil due) wake_at_utc_ms=...`, mencetak heartbeat
singkat agar terlihat setelah USB-Serial-JTAG re-enumerasi, lalu idle.

## Batas jujur

- Tidak ada Wi-Fi/MQTT/ESP-NOW; input sensor adalah feed sintetis.
- Tidak ada `tar-store-flash`; persistensi `SleepUntil` lintas restart dibuktikan
  di host dengan `WalStore` dan di emulator dengan RTC fast RAM, bukan dengan
  menulis flash dari firmware.
- Wake UART di board fisik belum tertangkap karena COM3 me-reset chip saat
  dibuka; urutan wake dibuktikan lewat log emulator dan transisi COM3 PnP.
- `tar-core` tidak diubah: tetap `#![no_std]`, zero-heap, tanpa `unsafe`.
