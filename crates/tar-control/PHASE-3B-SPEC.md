# Phase 3B Implementation Spec: TGM failure semantics (per ADR-021)

Status: Accepted (keputusan ADR-021)

## Keputusan (ringkas)

Pilihan desain (ADR-021, Accepted): A2 + B1 + C1 + D1 + E1.

- **A2** - tidak cascade: `fail(parent)` tidak mengubah state descendant.
- **B1** - state child tetap: child berada dalam state masing-masing (`Pending`/`Active`/`Done`/`Failed`).
- **C1** - tidak ada retry: `Failed` adalah terminal.
- **D1** - tidak ada cancellation.
- **E1** - tidak ada recovery otomatis.

Opsi opsional (A1, B2, C2, D2, E2) tidak dipilih; terminal immutable berlaku kecuali C2.

## Spesifikasi perilaku TGM v1 (wajib)

1. `fail(id)` mengubah state `id` menjadi `Failed` dan tidak mengubah state descendant.
2. Child dari parent yang terminal `Failed` tetap berada dalam state masing-masing (`Pending`/`Active`/`Done`/`Failed`) dan dapat `start`, `set_progress`, `complete`, `fail` mengikuti aturan v1.
3. `Failed` adalah terminal: tidak ada transisi dari `Failed`.
4. Tidak ada operasi retry, cancel, atau recovery otomatis.

## Invariant wajib

- `progress` selalu dalam `0..=100`; goal `Done` memiliki `progress == 100`.
- Tidak ada mutasi pada goal terminal (karena C2 tidak dipilih).
- `add_subgoal` mensyaratkan parent ada dan non-terminal; id parent < id child (acyclic).
- `next_ready` deterministik: pilih maksimum prioritas, lalu `GoalId` terkecil; hanya goal non-terminal tanpa child non-terminal.

## Acceptance criteria (terbuktikan)

1. `fail(parent)` tidak mengubah state descendant: setelah `fail(parent)`, state setiap child (dan seluruh descendant) tetap sama dengan sebelum (tidak berubah menjadi `Failed`).
2. Child dari parent yang terminal `Failed` tetap dapat `start`, `complete`, dan `next_ready` mengikuti aturan v1; tidak ada kendala dari status parent.
3. `Failed` adalah terminal: mutasi (`start`, `set_progress`, `set_priority`, `complete`, `fail`) pada id dengan state `Failed` mengembalikan `InvalidInput`.
4. Tidak ada operasi retry, cancel, atau recovery otomatis (API TGM tidak memiliki operasi tersebut).
5. Invariant wajib terpenuhi (progress `0..=100` dengan `Done => progress == 100`; terminal immutable; acyclic `parent id < child id`; `next_ready` deterministik).

## Rencana pengujian implementasi (EBR)

- Unit tests: `cargo test -p tar-control --test tgm` (lifecycle, `next_ready`, terminal rejection) dan `cargo test -p tar-control --test properties` (`prop_goal_tree_invariants`, `prop_policy_default_deny`, `prop_model_selection_deterministic`).
- Clean build + workspace: `cargo clean -p tar-control`, lalu `cargo test --workspace`. Baseline `main` commit `4cf227ace22b63e7e9bacb26aa14f2eda1fe688e`: **61 tes, 0 gagal**. Dengan 6 tes eksperimen pada branch `fase-3b-tgm-design` (commit tes `9c913a1bda68c5543179d6e4f36af63edabb665c`, commit laporan `1e4ebaa5e98af9eb020efcac122a773580ab7700`): **67 tes, 0 gagal**. Angka 70 di laporan eksperimen awal adalah kekeliruan hitung; sudah dikoreksi di `PHASE-3B-EXPERIMENT-REPORT.md`.
- Target MCU: `cargo check -p tar-control --target riscv32imc-unknown-none-elf` dan `cargo check -p tar-edge-c3 --target riscv32imc-unknown-none-elf` — **lulus** (diverifikasi 2026-12-21 pada commit `1e4ebaa5e98af9eb020efcac122a773580ab7700`; cross-compilation).
- Firmware + emulator: `cargo build --release -p tar-edge-c3 --bin tar-edge-c3 --features firmware --target riscv32imc-unknown-none-elf` + `espflash save-image --merge --chip esp32c3 --flash-size 4mb` → image 4 MiB; dijalankan di ESP-EMU v1.5.0 (`http://localhost:8001/`, chip `esp32c3`) dan mem-boot serta menghasilkan UART trace jalur RTC-wake. Bukti: `crates/tar-edge-c3/evidence/edge-phase3b-riscv-c3-uart.txt` dan `edge-phase3b-riscv-c3.png`.
- **Hardware verified (ESP32-C3 / COM3):** `espflash flash --port COM3 --chip esp32c3 --non-interactive --monitor` berhasil mem-flash ELF RV32IMC yang sama (chip rev v0.4, MAC `9c:13:9e:74:89:cc`). UART board menampilkan cold boot + 2 alert TCMP (frame 88 byte, CRC ok) + `SLEEP_UNTIL` (marker `0x54415245`); USB PnP menunjukkan COM3 hilang 1,886 detik lalu muncul kembali (RTC-timer wake). Bukti: `crates/tar-edge-c3/evidence/edge-phase3b-hw-c3-com3.txt`, `-monitor.log`, `-pnp.log`.
- **RTC wake langsung terverifikasi (COM3):** `python scripts/verify_com3_wake.py` membuka COM3 dengan Win32 `CreateFile` + `DTR_CONTROL_DISABLE`/`RTS_CONTROL_DISABLE` (tanpa reset saat buka), membaca melewati USB drop saat deep sleep, lalu membuka ulang saat re-enumerasi. UART board menampilkan `TAR-EDGE-C3 wake heartbeat 1..25/25` dan `idle after wake` — cancel dari inferred ke **directly verified**. Bukti: `crates/tar-edge-c3/evidence/edge-phase3b-hw-c3-wake-uart.txt`.
- **Batas bukti:** emulator **bukan** pengganti verifikasi hardware; semua klaim hardware verified bersumber dari board fisik COM3, bukan emulator. Baris `wake:` awal (sebelum USB re-enumerasi) tidak tertangkap, tetapi cabang wake dibuktikan langsung oleh heartbeat pasca-wake. Production code tidak berubah di Fase 3B.
- Lint/format: `cargo fmt -p tar-control -- --check`; `cargo clippy -p tar-control --all-targets` (tanpa warning tar-control).
- Ledger: `100x verify status --root .` (exit 0; 9 holds + 8 waived; mutasi 1/1 tertangkap per aturan tar-control).

## Bukti (pengujian yang mengunci perilaku ini)

- `crates/tar-control/tests/tgm.rs`
- `crates/tar-control/tests/properties.rs` (`prop_goal_tree_invariants`)
- `crates/tar-control/tests/tgm_phase3b_experiment.rs` (6 tes, branch `fase-3b-tgm-design`, commit `9c913a1bda68c5543179d6e4f36af63edabb665c`)
- `PHASE-3B-EXPERIMENT-REPORT.md` (branch `fase-3b-tgm-design`): hasil host 67 tes, 0 gagal; rekonsiliasi dengan ADR-021 Accepted; validasi cross-compile RISC-V.

## Referensi

- `ecosystem/docs/ADR-021-goal-failure-and-recovery.md`
- `ecosystem/docs/DESIGN-DECISIONS.md`
