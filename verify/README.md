# Verification ledger

Ledger 100x untuk properti Rust di repo ini. Ringkasan: **9 aturan `holds`**, **2 aturan retired**, dan **8 file waived** (lihat `ledger.tsv` dan `history.tsv`).

Jalankan dari root repo: `100x verify status --root .` - flag `--root .` diperlukan bila folder induk punya marker `.100x`, agar CLI membaca ledger repo ini dan bukan ledger kosong di folder induk.

## Aturan `holds`

- 6 properti exhaustive Rust Fase 2B di `crates/tar-edge-c3`: `state`, `transition`, `precondition`, `postcondition`, `invariant`, `liveness`.
  - Perintah: `cargo test -p tar-edge-c3 --test properties <nama> -- --exact` (lihat kolom `command`).
  - Mutasi: `verify/mutation/*.txt`; run gagal: `verify/red/*.txt`; edit cacat: `verify/edits/*.json`.
- 3 properti exhaustive Fase 3A di `crates/tar-control`: `tck-policy-default-deny`, `goal-tree-invariants`, `model-selection-deterministic`.
  - Perintah: `cargo test -p tar-control --test properties <nama> -- --exact`.
  - Edit cacat: `verify/edits/tar-control-*.json`; setiap aturan membunuh 1 dari 1 cacat (100%).

Setiap aturan membunuh 1 dari 1 cacat tertanam (100%).

## Aturan retired

Dua properti sampled Python Fase 2B (`tnr-gate-invariant`, `tnm-decay-transition`) di-retire dari ledger repo ini karena kode `TNR`/`TNM` pindah ke repo `experiments` (ADR-018). Bukti aslinya tetap ada di `history.tsv`; validasinya di repo `experiments`: `python -m unittest discover -s tnr_tnm/tests` (30 tes lulus).

## File waived

Glue/presentasi tanpa logika state: `crates/tar-edge-c3/examples/edge_demo.rs`, `crates/tar-edge-c3/src/bin/firmware.rs`, `crates/tar-edge-c3/src/lib.rs`, `crates/tar-edge-c3/src/trace.rs`, `experiments/tnr_tnm/__init__.py`, `experiments/tnr_tnm/run_experiments.py`, `scripts/check_phase2b.py`, `scripts/render_demo.py`.
