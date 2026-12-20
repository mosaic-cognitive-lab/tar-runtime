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

## Bukti (pengujian yang mengunci perilaku ini)

- `crates/tar-control/tests/tgm.rs`
- `crates/tar-control/tests/properties.rs` (`prop_goal_tree_invariants`)

## Referensi

- `ecosystem/docs/ADR-021-goal-failure-and-recovery.md`
- `ecosystem/docs/DESIGN-DECISIONS.md`
