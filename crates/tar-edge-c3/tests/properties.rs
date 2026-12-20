//! Enam properti (state, transitions, preconditions, postconditions, invariants, liveness)
//! yang menjalankan fungsi asli `tar-edge-c3` atas model kecil yang exhaustif.
//!
//! Setiap tes dinamai `prop_*` dan dipetakan satu baris di `verify/ledger.tsv`.

use std::fs;
use std::path::PathBuf;

use tar_core::{
    AgentId, AgentRecord, Clock, EventId, FakeClock, IdempotencyKey, InMemoryStore, Lifecycle,
    PersistentStore, Scheduler, TarError, TimerId, TurnArena, TurnBudget,
};
use tar_edge_c3::alert::{
    decode_alert_payload, decode_alert_tcmp, encode_alert_payload, encode_alert_tcmp, AlertMeta,
    ALERT_FRAME_MAX_LEN, ALERT_PAYLOAD_LEN, ALERT_PAYLOAD_TYPE,
};
use tar_edge_c3::runtime::{enqueue_sample, EdgeExecutor, EdgeState};
use tar_edge_c3::sleep::{plan_sleep, validate_wake_at, SleepPlan, SleepRequest};
use tar_edge_c3::trs::{AlertEvent, ReflexConfig, ReflexEngine, ReflexState};
use tar_edge_c3::EdgeError;
use tar_store_host::WalStore;
use tar_wire::TcmpKind;

const BUDGET: TurnBudget = TurnBudget {
    max_steps: 8,
    max_tool_calls: 4,
    max_output_bytes: 256,
    max_scratch_bytes: 1024,
};

fn temp_wal(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "tar-edge-prop-{}-{}-{}.twal",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(path.with_extension("compact.tmp"));
    path
}

fn cleanup_wal(path: &PathBuf) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("compact.tmp"));
}

/// State: semua konfigurasi valid menghasilkan engine di `Normal`; setiap observasi
/// hanya menghasilkan state `Normal` atau `Alerted`, dan `EdgeState` roundtrip utuh.
#[test]
fn prop_state_domain() {
    let thresholds = [i16::MIN, -100, 0, 2800, 3000, i16::MAX];
    let hystereses = [0i16, 200, 3000, i16::MAX];
    let samples = [i16::MIN, -1, 0, 2799, 2800, 2999, 3000, 3001, i16::MAX];
    for &threshold_cd in &thresholds {
        for &hysteresis_cd in &hystereses {
            let config = ReflexConfig::new(threshold_cd, hysteresis_cd);
            let valid = config.validate().is_ok();
            let created = ReflexEngine::new(config);
            assert_eq!(created.is_ok(), valid, "config {config:?}");
            let Ok(engine) = created else {
                continue;
            };
            assert_eq!(engine.state(), ReflexState::Normal);
            assert_eq!(engine.sample_count(), 0);
            assert_eq!(engine.alert_count(), 0);
            for first in samples {
                let mut e = engine;
                let d1 = e.observe(first);
                assert!(matches!(
                    d1.state,
                    ReflexState::Normal | ReflexState::Alerted
                ));
                assert!(d1.alert.is_none() || d1.state == ReflexState::Alerted);
                for second in samples {
                    let mut e2 = e;
                    let d2 = e2.observe(second);
                    assert!(matches!(
                        d2.state,
                        ReflexState::Normal | ReflexState::Alerted
                    ));
                    assert_eq!(e2.sample_count(), 2);
                    assert!(e2.alert_count() <= 2);
                    assert!(matches!(e2.config(), c if c == config));
                }
            }
            // Roundtrip state durabel untuk kedua state.
            for (state, last_alert) in [
                (ReflexState::Normal, None),
                (
                    ReflexState::Alerted,
                    Some(AlertEvent {
                        sample_cd: 3040,
                        threshold_cd,
                        hysteresis_cd,
                        sequence: 2,
                    }),
                ),
            ] {
                let edge = EdgeState {
                    reflex_state: state,
                    sample_count: 9,
                    alert_count: u32::from(last_alert.is_some()),
                    last_sample_cd: -12,
                    last_alert,
                };
                let bytes = edge.encode();
                assert_eq!(EdgeState::decode(&bytes).unwrap(), edge, "state {state:?}");
            }
        }
    }

    // SleepPlan hanya dua bentuk, dan DeepSleep selalu punya deadline > now.
    let now = 10_000u64;
    let empty: InMemoryStore<2, 4, 2, 64> = InMemoryStore::new();
    assert_eq!(
        plan_sleep(&empty, &[AgentId(1)], now).unwrap(),
        SleepPlan::StayAwake
    );
    for offset in [1u64, 2, 5_000] {
        let mut store: InMemoryStore<2, 4, 2, 64> = InMemoryStore::new();
        let mut agent = AgentRecord::new(AgentId(1), Lifecycle::Sleeping);
        agent.wake_at_utc_ms = Some(now + offset);
        store.insert_agent(agent).unwrap();
        assert_eq!(
            plan_sleep(&store, &[AgentId(1)], now).unwrap(),
            SleepPlan::DeepSleep {
                wake_at_utc_ms: now + offset
            }
        );
    }
}

/// Transitions: crossing `Normal -> Alerted` terjadi tepat saat `sample >= threshold`
/// dengan satu alert; `Alerted -> Normal` tepat saat `sample <= threshold - hysteresis`;
/// di dalam band state tidak berubah dan tidak ada alert.
#[test]
fn prop_transitions() {
    let config = ReflexConfig::new(3000, 200);
    let release = config.release_level_cd();
    assert_eq!(release, 2800);
    let samples = [2700, 2800, 2801, 2999, 3000, 3001, 3500];
    for &first in &samples {
        let mut e = ReflexEngine::new(config).unwrap();
        let d1 = e.observe(first);
        if first >= 3000 {
            assert_eq!(d1.state, ReflexState::Alerted);
            let alert = d1.alert.expect("crossing must alert");
            assert_eq!(alert.sample_cd, first);
            assert_eq!(alert.threshold_cd, 3000);
            assert_eq!(alert.hysteresis_cd, 200);
            assert_eq!(alert.sequence, 1);
        } else {
            assert_eq!(d1.state, ReflexState::Normal);
            assert!(d1.alert.is_none());
        }
        let state_after_first = e.state();
        for &second in &samples {
            let mut e2 = e;
            let d2 = e2.observe(second);
            match state_after_first {
                ReflexState::Normal => {
                    if second >= 3000 {
                        assert_eq!(d2.state, ReflexState::Alerted);
                        let alert = d2.alert.expect("normal crossing must alert");
                        assert_eq!(alert.sample_cd, second);
                        assert_eq!(alert.sequence, 1);
                    } else {
                        assert_eq!(d2.state, ReflexState::Normal);
                        assert!(d2.alert.is_none());
                    }
                }
                ReflexState::Alerted => {
                    assert!(d2.alert.is_none(), "no alert while already alerted");
                    if second <= release {
                        assert_eq!(d2.state, ReflexState::Normal, "release at {second}");
                    } else {
                        assert_eq!(d2.state, ReflexState::Alerted, "hold at {second}");
                    }
                }
            }
            assert_eq!(e2.sample_count(), 2);
            // Jumlah alert sama dengan jumlah crossing Normal -> Alerted.
            let crossings = u32::from(first >= 3000)
                + u32::from(state_after_first == ReflexState::Normal && second >= 3000);
            assert_eq!(e2.alert_count(), crossings);
        }
    }
}

/// Preconditions: hysteresis negatif atau overflow `threshold - hysteresis` ditolak
/// dengan `InvalidInput`; `wake_at <= now` ditolak eksplisit; batas valid diterima.
#[test]
fn prop_preconditions() {
    for &threshold_cd in &[i16::MIN, -1, 0, 1, 3000, i16::MAX] {
        for hysteresis_cd in [-32768i16, -1] {
            assert_eq!(
                ReflexEngine::new(ReflexConfig::new(threshold_cd, hysteresis_cd)).unwrap_err(),
                TarError::InvalidInput
            );
        }
        let overflow = threshold_cd.checked_sub(1).is_none();
        let result = ReflexConfig::new(threshold_cd, 1).validate();
        if overflow {
            assert_eq!(result.unwrap_err(), TarError::InvalidInput);
        } else {
            assert!(result.is_ok());
        }
        // hysteresis 0 selalu valid (threshold - 0 tidak overflow).
        assert!(ReflexConfig::new(threshold_cd, 0).validate().is_ok());
    }
    // Batas valid lain.
    assert!(ReflexConfig::new(i16::MAX, i16::MAX).validate().is_ok());
    assert!(ReflexConfig::new(0, i16::MAX).validate().is_ok());

    for &now in &[0u64, 1, 1_000, u64::MAX - 1] {
        for &wake in &[0u64, now.saturating_sub(1), now] {
            if wake <= now {
                assert_eq!(validate_wake_at(wake, now), Err(TarError::InvalidInput));
                assert_eq!(
                    SleepRequest::new(TimerId(7), wake, now),
                    Err(TarError::InvalidInput)
                );
            }
        }
        let wake = now.checked_add(1);
        if let Some(wake) = wake {
            assert_eq!(validate_wake_at(wake, now), Ok(()));
            let req = SleepRequest::new(TimerId(7), wake, now).unwrap();
            assert_eq!(req.validate_at(now), Ok(()));
            assert_eq!(req.validate_at(wake), Err(TarError::InvalidInput));
            if let Some(later) = wake.checked_add(1) {
                assert_eq!(req.validate_at(later), Err(TarError::InvalidInput));
            }
        }
    }
    // Scheduler edge tidak pernah menjadwalkan timer dengan deadline <= now.
    let mut store: InMemoryStore<2, 4, 2, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    let clock = FakeClock::new(50_000);
    let mut executor = EdgeExecutor::new(ReflexConfig::new(3000, 200), 1_000).unwrap();
    enqueue_sample(
        &mut store,
        AgentId(1),
        EventId(1),
        1,
        3500,
        50_000,
        IdempotencyKey(1),
    )
    .unwrap();
    let mut scheduler: Scheduler<2> = Scheduler::new(2);
    let mut arena_buf = [0u8; 128];
    let mut arena = TurnArena::new(&mut arena_buf);
    scheduler
        .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 2)
        .unwrap();
    let agent = store.load_agent(AgentId(1)).unwrap();
    assert_eq!(agent.lifecycle, Lifecycle::Sleeping);
    let wake_at = agent.wake_at_utc_ms.unwrap();
    assert!(wake_at > clock.now_utc_ms());
}

/// Postconditions: setiap alert yang dipancarkan menjadi frame TCMP yang decode balik
/// dengan field/kind/CRC cocok; `plan_sleep` mengembalikan deadline timer pending paling awal.
#[test]
fn prop_postconditions() {
    let mut engine = ReflexEngine::new(ReflexConfig::new(3000, 200)).unwrap();
    let trace = [2200, 2850, 3040, 3500, 3400, 2900, 2810, 2600, 3000, 3100];
    let mut alerts = Vec::new();
    for sample in trace {
        if let Some(alert) = engine.observe(sample).alert {
            alerts.push(alert);
        }
    }
    assert_eq!(alerts.len(), 2);
    // Alert sintetis dengan nilai batas.
    alerts.push(AlertEvent {
        sample_cd: i16::MIN,
        threshold_cd: i16::MAX,
        hysteresis_cd: 0,
        sequence: 77,
    });
    alerts.push(AlertEvent {
        sample_cd: -1,
        threshold_cd: 0,
        hysteresis_cd: 1,
        sequence: u32::MAX,
    });

    for (i, alert) in alerts.iter().enumerate() {
        let meta = AlertMeta {
            priority: (i % 4) as u8,
            message_id: i as u64 + 1,
            correlation_id: i as u64 * 3,
            timestamp_ms: 1_700_000_000_000 + i as u64,
            from_agent: 1,
            from_module: 1,
            from_node: 1,
            to_agent: 2,
            to_module: 3,
            to_node: 4,
            goal_id: 5,
            deadline_ms: 6_000,
        };
        let mut frame = [0u8; ALERT_FRAME_MAX_LEN + 4];
        let n = encode_alert_tcmp(alert, &meta, &mut frame).unwrap();
        assert_eq!(n, ALERT_FRAME_MAX_LEN);
        let (decoded, consumed) = decode_alert_tcmp(&frame[..n]).unwrap();
        assert_eq!(consumed, n);
        assert_eq!(decoded.alert, *alert);
        assert_eq!(decoded.envelope.kind, TcmpKind::Event);
        assert_eq!(decoded.envelope.payload_type, ALERT_PAYLOAD_TYPE);
        assert_eq!(decoded.envelope.message_id, meta.message_id);
        assert_eq!(decoded.envelope.priority, meta.priority);
        assert_eq!(decoded.envelope.correlation_id, meta.correlation_id);
        assert_eq!(decoded.envelope.timestamp_ms, meta.timestamp_ms);
        assert_eq!(decoded.envelope.from_agent, meta.from_agent);
        assert_eq!(decoded.envelope.to_agent, meta.to_agent);
        assert_eq!(decoded.envelope.goal_id, meta.goal_id);
        assert_eq!(decoded.envelope.deadline_ms, meta.deadline_ms);
        assert_eq!(decoded.envelope.payload.len(), ALERT_PAYLOAD_LEN);

        let mut payload = [0u8; ALERT_PAYLOAD_LEN];
        encode_alert_payload(alert, &mut payload);
        assert_eq!(payload[0], 1);
        assert_eq!(payload[1], 0);
        assert_eq!(decode_alert_payload(&payload).unwrap(), *alert);

        // Satu bit salah di payload harus ditolak CRC.
        let mut corrupt = frame;
        corrupt[tar_wire::TCMP_HEADER_LEN] ^= 0x80;
        assert_eq!(
            decode_alert_tcmp(&corrupt[..n]),
            Err(EdgeError::Wire(tar_wire::WireError::ChecksumMismatch))
        );
    }

    // plan_sleep memilih timer pending paling awal dari semua agen Sleeping.
    let now = 1_000u64;
    let offsets = [10u64, 20, 30, 40];
    for &a in &offsets {
        for &b in &offsets {
            let mut store: InMemoryStore<4, 4, 4, 64> = InMemoryStore::new();
            for (id, offset, lifecycle) in [
                (1, a, Lifecycle::Sleeping),
                (2, b, Lifecycle::Sleeping),
                (3, a.min(b) + 100, Lifecycle::Enabled),
            ] {
                let mut agent = AgentRecord::new(AgentId(id), lifecycle);
                agent.wake_at_utc_ms = Some(now + offset);
                store.insert_agent(agent).unwrap();
            }
            let expected = now + a.min(b);
            assert_eq!(
                plan_sleep(
                    &store,
                    &[AgentId(1), AgentId(2), AgentId(3), AgentId(9)],
                    now
                )
                .unwrap(),
                SleepPlan::DeepSleep {
                    wake_at_utc_ms: expected
                },
                "a={a} b={b}"
            );
            // Jika salah satu timer sudah jatuh tempo, node harus StayAwake.
            assert_eq!(
                plan_sleep(&store, &[AgentId(1), AgentId(2)], now + a.min(b)).unwrap(),
                SleepPlan::StayAwake
            );
        }
    }
}

/// Invariants: sampel di bawah threshold dari Normal tidak pernah alert; band hysteresis
/// tidak chatter; jumlah alert sama dengan crossing; kapasitas penuh mengembalikan error.
#[test]
fn prop_invariants() {
    let config = ReflexConfig::new(3000, 200);
    let samples = [2200, 2800, 2801, 2999, 3000, 3001, 3500];
    // Semua 7^3 = 343 urutan dicoba untuk dua konfigurasi batas.
    for &(threshold, hysteresis) in &[
        (3000i16, 200i16),
        (0, 0),
        (i16::MAX, 0),
        (i16::MAX, i16::MAX),
        (i16::MIN, 0),
    ] {
        let cfg = ReflexConfig::new(threshold, hysteresis);
        let rel = cfg.release_level_cd();
        for &s1 in &samples {
            for &s2 in &samples {
                for &s3 in &samples {
                    let mut engine = ReflexEngine::new(cfg).unwrap();
                    let mut crossings = 0u32;
                    let mut prev_state = engine.state();
                    let mut prev_alert = false;
                    for s in [s1, s2, s3] {
                        let d = engine.observe(s);
                        if prev_state == ReflexState::Normal && s >= threshold {
                            crossings += 1;
                            assert!(d.alert.is_some(), "alert missing at crossing");
                            assert_eq!(d.state, ReflexState::Alerted);
                        }
                        if prev_state == ReflexState::Normal && s < threshold {
                            assert!(d.alert.is_none(), "below threshold must stay silent");
                            assert_eq!(d.state, ReflexState::Normal);
                        }
                        if prev_state == ReflexState::Alerted {
                            assert!(d.alert.is_none(), "alert only on crossing");
                            if s <= rel {
                                assert_eq!(d.state, ReflexState::Normal);
                            } else {
                                assert_eq!(d.state, ReflexState::Alerted);
                            }
                        }
                        assert!(d.alert.is_none() || !prev_alert, "no back-to-back alerts");
                        if let Some(alert) = d.alert {
                            assert_eq!(alert.sequence, crossings);
                            assert_eq!(alert.threshold_cd, threshold);
                            assert_eq!(alert.hysteresis_cd, hysteresis);
                            assert_eq!(alert.sample_cd, s);
                        }
                        prev_alert = d.alert.is_some();
                        prev_state = d.state;
                    }
                    assert_eq!(engine.alert_count(), crossings);
                    assert_eq!(engine.sample_count(), 3);
                }
            }
        }
    }
    // Band `(release, threshold)` tidak chatter: Alerted tetap Alerted tanpa alert.
    let mut engine = ReflexEngine::new(config).unwrap();
    assert!(engine.observe(3000).alert.is_some());
    for s in [2900, 2801, 2999, 2950, 2801] {
        let d = engine.observe(s);
        assert_eq!(d.state, ReflexState::Alerted);
        assert!(d.alert.is_none());
    }
    assert_eq!(engine.alert_count(), 1);

    // Kapasitas penuh -> CapacityExceeded eksplisit, event pertama tidak hilang.
    let mut tiny: InMemoryStore<1, 1, 1, 16> = InMemoryStore::new();
    tiny.insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    enqueue_sample(
        &mut tiny,
        AgentId(1),
        EventId(1),
        1,
        2200,
        1000,
        IdempotencyKey(1),
    )
    .unwrap();
    assert_eq!(
        enqueue_sample(
            &mut tiny,
            AgentId(1),
            EventId(2),
            2,
            3040,
            1000,
            IdempotencyKey(2),
        ),
        Err(TarError::CapacityExceeded)
    );
    assert!(tiny.next_pending_event(AgentId(1), 1000).is_some());
}

/// Liveness: di bawah store durabel dan jam adil, timer SleepUntil yang tersimpan
/// dimaterialisasi menjadi Wake pada boot berikutnya; aliran panas menghasilkan alert.
#[test]
fn prop_liveness() {
    let path = temp_wal("liveness");
    let t0 = 1_700_000_000_000u64;
    let sleep_ms = 2_000u64;
    {
        let mut store: WalStore<256> = WalStore::open(&path, true).unwrap();
        store
            .upsert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
            .unwrap();
        let clock = FakeClock::new(t0);
        enqueue_sample(
            &mut store,
            AgentId(1),
            EventId(1),
            1,
            3040,
            t0,
            IdempotencyKey(1),
        )
        .unwrap();
        let mut executor = EdgeExecutor::new(ReflexConfig::new(3000, 200), sleep_ms).unwrap();
        let mut scheduler: Scheduler<4> = Scheduler::new(3);
        let mut arena_buf = [0u8; 512];
        let mut arena = TurnArena::new(&mut arena_buf);
        let summary = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(summary.dispatches, 1);
        assert_eq!(summary.timers_materialized, 0);
        let agent = store.load_agent(AgentId(1)).unwrap();
        assert_eq!(agent.lifecycle, Lifecycle::Sleeping);
        assert_eq!(agent.wake_at_utc_ms, Some(t0 + sleep_ms));
        assert_eq!(
            plan_sleep(&store, &[AgentId(1)], t0).unwrap(),
            SleepPlan::DeepSleep {
                wake_at_utc_ms: t0 + sleep_ms
            }
        );
        let state = EdgeState::from_agent_state(&agent.state).unwrap();
        assert_eq!(state.alert_count, 1);
        assert_eq!(state.reflex_state, ReflexState::Alerted);
    }
    // Restart: state dan timer pulih; sebelum due tidak ada wake, tepat due timer materialisasi.
    {
        let mut store: WalStore<256> = WalStore::open(&path, true).unwrap();
        let agent = store.load_agent(AgentId(1)).unwrap();
        assert_eq!(agent.lifecycle, Lifecycle::Sleeping);
        assert_eq!(agent.wake_at_utc_ms, Some(t0 + sleep_ms));
        let mut executor = EdgeExecutor::new(ReflexConfig::new(3000, 200), sleep_ms).unwrap();
        let mut scheduler: Scheduler<4> = Scheduler::new(3);
        let mut arena_buf = [0u8; 512];
        let mut clock = FakeClock::new(t0 + sleep_ms - 1);
        let mut arena = TurnArena::new(&mut arena_buf);
        let early = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(early.timers_materialized, 0);
        assert_eq!(early.dispatches, 0);
        assert!(early.idle);

        clock.advance_ms(1);
        let mut arena = TurnArena::new(&mut arena_buf);
        let due = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(due.timers_materialized, 1);
        assert_eq!(due.dispatches, 1);
        let agent = store.load_agent(AgentId(1)).unwrap();
        assert_eq!(agent.lifecycle, Lifecycle::Enabled);
        assert_eq!(agent.wake_at_utc_ms, None);
        let state = EdgeState::from_agent_state(&agent.state).unwrap();
        assert_eq!(state.alert_count, 1);
        assert_eq!(state.reflex_state, ReflexState::Alerted);

        // Aliran panas berulang setelah wake: alert berikutnya (seq 2) dapat dipancarkan.
        enqueue_sample(
            &mut store,
            AgentId(1),
            EventId(2),
            2,
            3100,
            clock.now_utc_ms(),
            IdempotencyKey(2),
        )
        .unwrap();
        let mut arena = TurnArena::new(&mut arena_buf);
        let next = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(next.dispatches, 1);
        let agent = store.load_agent(AgentId(1)).unwrap();
        let state = EdgeState::from_agent_state(&agent.state).unwrap();
        // Masih Alerted (hysteresis belum release), jadi tidak ada crossing baru.
        assert_eq!(state.alert_count, 1);
        assert_eq!(state.sample_count, 2);
    }
    cleanup_wal(&path);

    // Tanpa tidur setelah alert (sleep_after_alert_ms = 0): selesai langsung, timer tidak ada.
    let mut store: InMemoryStore<2, 4, 2, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    let clock = FakeClock::new(9_000);
    let mut executor = EdgeExecutor::new(ReflexConfig::new(3000, 200), 0).unwrap();
    enqueue_sample(
        &mut store,
        AgentId(1),
        EventId(1),
        1,
        3040,
        9_000,
        IdempotencyKey(1),
    )
    .unwrap();
    let mut scheduler: Scheduler<2> = Scheduler::new(2);
    let mut arena_buf = [0u8; 128];
    let mut arena = TurnArena::new(&mut arena_buf);
    let summary = scheduler
        .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 2)
        .unwrap();
    assert_eq!(summary.dispatches, 1);
    let agent = store.load_agent(AgentId(1)).unwrap();
    assert_eq!(agent.lifecycle, Lifecycle::Enabled);
    assert_eq!(agent.wake_at_utc_ms, None);
}
