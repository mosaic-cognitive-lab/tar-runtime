use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use tar_core::{
    AgentExecutor, AgentId, AgentRecord, Clock, DeliveryState, EventEnvelope, EventId, EventKind,
    FakeClock, FixedBuf, IdempotencyKey, Lifecycle, PersistentStore, Revision, Scheduler,
    TarError, TimerId, TurnArena, TurnBudget, TurnId, TurnOutcome,
};
use tar_store_host::WalStore;

const BUDGET: TurnBudget = TurnBudget {
    max_steps: 10,
    max_tool_calls: 2,
    max_output_bytes: 64,
    max_scratch_bytes: 256,
};

fn temp_wal_path(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("tar_wal_test_{}_{}.twal", name, std::process::id()));
    let _ = fs::remove_file(&p);
    let _ = fs::remove_file(p.with_extension("compact.tmp"));
    p
}

fn make_event(id: u64, agent: u64, seq: u64, key: u64, payload: &[u8]) -> EventEnvelope<64> {
    EventEnvelope {
        event_id: EventId(id),
        agent_id: AgentId(agent),
        kind: EventKind::Input,
        schema_version: 1,
        enqueue_seq: seq,
        created_utc_ms: 1_000,
        not_before_utc_ms: None,
        idempotency_key: IdempotencyKey(key),
        payload: FixedBuf::from_slice(payload).unwrap(),
        attempt_count: 0,
        state: DeliveryState::Pending,
    }
}

struct EchoSleepExec;
impl AgentExecutor<64> for EchoSleepExec {
    fn execute_turn(
        &mut self,
        _agent: &AgentRecord<64>,
        event: &EventEnvelope<64>,
        _turn_id: TurnId,
        _budget: TurnBudget,
        arena: &mut TurnArena<'_>,
        clock: &dyn Clock,
    ) -> TurnOutcome<64> {
        let copy = arena.copy_slice(event.payload.as_slice()).unwrap();
        if copy == b"sleep" {
            TurnOutcome::SleepUntil {
                next_state: FixedBuf::from_slice(b"nap").unwrap(),
                timer_id: TimerId(77),
                wake_at_utc_ms: clock.now_utc_ms() + 3_000,
            }
        } else if event.kind == EventKind::Wake {
            TurnOutcome::Completed {
                next_state: FixedBuf::from_slice(b"woke_ok").unwrap(),
            }
        } else {
            TurnOutcome::Completed {
                next_state: FixedBuf::from_slice(copy).unwrap(),
            }
        }
    }
}

#[test]
fn restart_recovery_preserves_state_idempotency_and_sleep_timer() {
    let path = temp_wal_path("restart");
    let mut clock = FakeClock::new(10_000);
    let mut arena_mem = [0u8; 256];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<4> = Scheduler::new(3);
    let mut exec = EchoSleepExec;

    // Sesi 1: terima event sleep, jalankan turn, lalu tutup store (simulasi restart).
    {
        let mut store: WalStore<64> = WalStore::open(&path, true).unwrap();
        store
            .upsert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
            .unwrap();
        store
            .enqueue_event(make_event(1, 1, 1, 555, b"sleep"))
            .unwrap();
        sched
            .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
            .unwrap();
        assert_eq!(store.load_agent(AgentId(1)).unwrap().lifecycle, Lifecycle::Sleeping);
    }

    // Sesi 2: buka kembali dari disk, cek idempotensi & wake timer setelah deadline.
    {
        let mut store: WalStore<64> = WalStore::open(&path, true).unwrap();
        assert_eq!(store.load_agent(AgentId(1)).unwrap().lifecycle, Lifecycle::Sleeping);
        // Duplikat event yang sudah Committed tetap mengembalikan EventId lama.
        assert_eq!(
            store.enqueue_event(make_event(2, 1, 2, 555, b"sleep")),
            Ok(EventId(1))
        );
        clock.advance_ms(3_000);
        let summary = sched
            .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
            .unwrap();
        assert_eq!(summary.timers_materialized, 1);
        assert_eq!(summary.dispatches, 1);
        assert_eq!(
            store.load_agent(AgentId(1)).unwrap().state.as_slice(),
            b"woke_ok"
        );
    }

    let _ = fs::remove_file(&path);
}

#[test]
fn crash_torn_tail_is_truncated_safely_and_compacts() {
    let path = temp_wal_path("torn");
    {
        let mut store: WalStore<64> = WalStore::open(&path, true).unwrap();
        store
            .upsert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
            .unwrap();
        store.enqueue_event(make_event(1, 1, 1, 1, b"ok")).unwrap();
    }

    // Simulasi crash mid-write: tambahkan 11 byte sampah/terpotong ke ekor WAL.
    {
        let mut raw = OpenOptions::new().append(true).open(&path).unwrap();
        raw.write_all(b"TWAL\x01\x03\x0f\x00\x00\x00X").unwrap();
        raw.sync_all().unwrap();
    }

    let mut recovered: WalStore<64> = WalStore::open(&path, true).unwrap();
    assert_eq!(recovered.stats().recovered_torn_bytes, 11);
    assert_eq!(
        recovered.load_agent(AgentId(1)).unwrap().state_rev,
        Revision(0)
    );
    assert!(recovered.get_event(EventId(1)).is_some());

    // Jalankan turn lalu compact — ukuran file wajib menyusut drastis.
    let clock = FakeClock::new(2_000);
    let mut arena_mem = [0u8; 128];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<2> = Scheduler::new(2);
    let mut exec = EchoSleepExec;
    for i in 2..=20u64 {
        recovered
            .enqueue_event(make_event(i, 1, i, i, b"data"))
            .unwrap();
    }
    sched
        .pump(&mut recovered, &mut exec, &clock, &mut arena, BUDGET, 25)
        .unwrap();
    let before = recovered.stats().wal_bytes;
    let after_stats = recovered.compact().unwrap();
    assert!(after_stats.wal_bytes < before);

    // Pastikan revisi & state tetap utuh setelah dibuka ulang pasca-kompaksi.
    drop(recovered);
    let reopened: WalStore<64> = WalStore::open(&path, true).unwrap();
    assert_eq!(reopened.load_agent(AgentId(1)).unwrap().state_rev, Revision(20));
    assert_eq!(reopened.load_agent(AgentId(1)).unwrap().state.as_slice(), b"data");

    let _ = fs::remove_file(&path);
}

#[test]
fn stale_revision_rejected_and_wal_throughput_smoke() {
    let path = temp_wal_path("bench");
    let mut store: WalStore<64> = WalStore::open(&path, false).unwrap();
    store
        .upsert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();

    let clock = FakeClock::new(1_000);
    let mut arena_mem = [0u8; 128];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<1> = Scheduler::new(2);
    let mut exec = EchoSleepExec;

    let start = Instant::now();
    for i in 1..=1_000u64 {
        store
            .enqueue_event(make_event(i, 1, i, i, b"fast"))
            .unwrap();
        sched
            .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 1)
            .unwrap();
    }
    let elapsed = start.elapsed();
    println!(
        "WAL buffered: 1000 enqueue+commit turns in {:?} (wal_bytes={})",
        elapsed,
        store.stats().wal_bytes
    );

    let err = store.commit_turn(tar_core::TurnCommit {
        agent_id: AgentId(1),
        turn_id: TurnId(9999),
        definition_rev: Revision(1),
        expected_state_rev: Revision(5),
        new_state_rev: Revision(6),
        source_event_id: EventId(1),
        next_lifecycle: Lifecycle::Enabled,
        next_state: FixedBuf::new(),
        continuation_event: None,
        schedule_timer: None,
    });
    assert_eq!(err, Err(TarError::StaleRevision));
    let _ = fs::remove_file(&path);
}
