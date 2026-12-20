# Verification ledger - Fase 2B

Ledger 100x untuk Fase 2B. Ringkasan: **8 aturan `holds`** dan **8 file waived** (lihat `ledger.tsv` dan `history.tsv`).

## Aturan `holds`

- 6 properti exhaustive Rust di `crates/tar-edge-c3`: `state`, `transition`, `precondition`, `postcondition`, `invariant`, `liveness`.
  - Perintah: `cargo test -p tar-edge-c3 --test properties <nama> -- --exact` (lihat kolom `command`).
  - Mutasi: `verify/mutation/*.txt`; run gagal: `verify/red/*.txt`; edit cacat: `verify/edits/*.json`.
- 2 properti sampled Python untuk model di repo `experiments`:
  - `tnr-gate-invariant` (`tnr.py`) dan `tnm-decay-transition` (`tnm.py`).
  - Perintah di ledger memakai path monorepo `experiments/tnr_tnm/...`; di repo `experiments` pathnya `tnr_tnm/...` dengan perintah `python -m unittest discover -s tnr_tnm/tests -p test_tnr.py` atau `test_tnm.py`.

Setiap aturan membunuh 1 dari 1 cacat tertanam (100%).

## File waived

Glue/presentasi tanpa logika state: `crates/tar-edge-c3/examples/edge_demo.rs`, `crates/tar-edge-c3/src/bin/firmware.rs`, `crates/tar-edge-c3/src/lib.rs`, `crates/tar-edge-c3/src/trace.rs`, `experiments/tnr_tnm/__init__.py`, `experiments/tnr_tnm/run_experiments.py`, `scripts/check_phase2b.py`, `scripts/render_demo.py`.
