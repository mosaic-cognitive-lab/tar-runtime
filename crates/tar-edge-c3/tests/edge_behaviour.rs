use std::fs;
use std::path::PathBuf;

use tar_core::{
    AgentId, AgentRecord, Clock, EventEnvelope, EventId, EventKind, FakeClock, FixedBuf,
    IdempotencyKey, InMemoryStore, Lifecycle, PersistentStore, Scheduler, TarError, TimerId,
    TurnArena, TurnBudget,
};
use tar_edge_c3::alert::{
    decode_alert_payload, decode_alert_tcmp, encode_alert_payload, encode_alert_tcmp, AlertMeta,
    ALERT_FRAME_MAX_LEN, ALERT_PAYLOAD_LEN, ALERT_PAYLOAD_TYPE,
};
use tar_edge_c3::runtime::{enqueue_sample, EdgeExecutor, EdgeState, EDGE_STATE_LEN};
use tar_edge_c3::sleep::{plan_sleep, validate_wake_at, SleepPlan, SleepRequest};
use tar_edge_c3::trace::{
    trace_config, EXPECTED_ALERT_SAMPLES_CD, EXPECTED_FINAL_STATE, SAMPLE_TRACE_CD,
};
use tar_edge_c3::trs::{AlertEvent, ReflexConfig, ReflexEngine, ReflexState};
use tar_edge_c3::EdgeError;
use tar_store_host::WalStore;
use tar_wire::{encode_tcmp, TcmpEnvelope, TcmpKind, WireError, TCMP_VERSION};

const BUDGET: TurnBudget = TurnBudget {
    max_steps: 8,
    max_tool_calls: 4,
    max_output_bytes: 256,
    max_scratch_bytes: 1024,
};

fn temp_wal(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "tar-edge-c3-{}-{}-{}.twal",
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

#[test]
fn below_threshold_samples_from_normal_stay_silent() {
    let mut engine = ReflexEngine::new(trace_config()).unwrap();
    for sample in [2200, 2850, 2999, -100, 0] {
        let decision = engine.observe(sample);
        assert_eq!(decision.state, ReflexState::Normal);
        assert!(decision.alert.is_none());
    }
    assert_eq!(engine.state(), ReflexState::Normal);
    assert_eq!(engine.sample_count(), 5);
    assert_eq!(engine.alert_count(), 0);
}

#[test]
fn exact_threshold_crossing_emits_exactly_one_alert() {
    let mut engine = ReflexEngine::new(trace_config()).unwrap();
    let d1 = engine.observe(3000);
    assert_eq!(d1.state, ReflexState::Alerted);
    let alert = d1.alert.expect("threshold crossing must alert");
    assert_eq!(
        alert,
        AlertEvent {
            sample_cd: 3000,
            threshold_cd: 3000,
            hysteresis_cd: 200,
            sequence: 1,
        }
    );
    // Sampel lebih panas berikutnya tidak memicu alert kedua.
    for sample in [3001, 3500, 3000] {
        let d = engine.observe(sample);
        assert_eq!(d.state, ReflexState::Alerted);
        assert!(d.alert.is_none());
    }
    assert_eq!(engine.alert_count(), 1);
}

#[test]
fn hysteresis_band_never_chatters_and_rearm_emits_new_sequence() {
    let mut engine = ReflexEngine::new(trace_config()).unwrap();
    assert_eq!(engine.observe(3040).alert.unwrap().sequence, 1);
    assert_eq!(engine.state(), ReflexState::Alerted);

    // Di dalam band (2801..=2999) state tetap Alerted tanpa alert baru.
    for sample in [2999, 2900, 2801, 2950] {
        let d = engine.observe(sample);
        assert_eq!(d.state, ReflexState::Alerted);
        assert!(d.alert.is_none());
    }
    // Tepat di release level melepas state tanpa alert.
    let release = engine.observe(2800);
    assert_eq!(release.state, ReflexState::Normal);
    assert!(release.alert.is_none());

    // Dingin lalu panas lagi -> crossing kedua dengan sequence 2.
    assert!(engine.observe(2600).alert.is_none());
    let second = engine.observe(3000);
    assert_eq!(second.state, ReflexState::Alerted);
    let alert = second.alert.expect("re-armed crossing must alert");
    assert_eq!(alert.sequence, 2);
    assert_eq!(alert.sample_cd, 3000);
    assert_eq!(engine.alert_count(), 2);
}

#[test]
fn invalid_reflex_config_is_refused_with_invalid_input() {
    assert_eq!(
        ReflexEngine::new(ReflexConfig::new(3000, -1)).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        ReflexEngine::new(ReflexConfig::new(i16::MIN, 1)).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        ReflexEngine::new(ReflexConfig::new(i16::MIN, 2)).unwrap_err(),
        TarError::InvalidInput
    );
    // Batas valid tetap diterima.
    assert!(ReflexEngine::new(ReflexConfig::new(i16::MAX, 0)).is_ok());
    assert!(ReflexEngine::new(ReflexConfig::new(i16::MAX, i16::MAX)).is_ok());
    assert!(ReflexEngine::new(ReflexConfig::new(i16::MIN, 0)).is_ok());
    assert!(ReflexEngine::new(ReflexConfig::new(0, i16::MAX)).is_ok());
}

#[test]
fn alert_payload_and_tcmp_frame_roundtrip() {
    let mut engine = ReflexEngine::new(trace_config()).unwrap();
    let alert = engine.observe(3040).alert.unwrap();
    let meta = AlertMeta::edge_default(42, 1_700_000_000_000);
    let mut frame = [0u8; ALERT_FRAME_MAX_LEN + 8];
    let written = encode_alert_tcmp(&alert, &meta, &mut frame).unwrap();
    assert_eq!(written, ALERT_FRAME_MAX_LEN);

    let (decoded, consumed) = decode_alert_tcmp(&frame[..written]).unwrap();
    assert_eq!(consumed, written);
    assert_eq!(decoded.alert, alert);
    assert_eq!(decoded.envelope.kind, TcmpKind::Event);
    assert_eq!(decoded.envelope.payload_type, ALERT_PAYLOAD_TYPE);
    assert_eq!(decoded.envelope.message_id, 42);
    assert_eq!(decoded.envelope.timestamp_ms, 1_700_000_000_000);
    assert_eq!(decoded.envelope.from_module, 1);
    assert_eq!(decoded.envelope.to_agent, 1);
    assert_eq!(decoded.envelope.payload.len(), ALERT_PAYLOAD_LEN);

    // Buffer terlalu kecil ditolak.
    let mut small = [0u8; ALERT_FRAME_MAX_LEN - 1];
    assert_eq!(
        encode_alert_tcmp(&alert, &meta, &mut small),
        Err(EdgeError::Wire(WireError::BufferTooSmall))
    );
}

#[test]
fn corrupted_truncated_and_mistyped_frames_are_rejected() {
    let mut engine = ReflexEngine::new(trace_config()).unwrap();
    let alert = engine.observe(3040).alert.unwrap();
    let meta = AlertMeta::edge_default(7, 1234);
    let mut frame = [0u8; ALERT_FRAME_MAX_LEN];
    let written = encode_alert_tcmp(&alert, &meta, &mut frame).unwrap();

    // Bit flip di payload -> ChecksumMismatch.
    let mut corrupted = frame;
    corrupted[tar_wire::TCMP_HEADER_LEN] ^= 0x01;
    assert_eq!(
        decode_alert_tcmp(&corrupted[..written]),
        Err(EdgeError::Wire(WireError::ChecksumMismatch))
    );

    // Bit flip di header -> invalid magic bila magic rusak, selain itu ChecksumMismatch.
    let mut bad_magic = frame;
    bad_magic[0] ^= 0xFF;
    assert_eq!(
        decode_alert_tcmp(&bad_magic[..written]),
        Err(EdgeError::Wire(WireError::InvalidMagic))
    );
    let mut bad_msg_id = frame;
    bad_msg_id[10] ^= 0x01;
    assert_eq!(
        decode_alert_tcmp(&bad_msg_id[..written]),
        Err(EdgeError::Wire(WireError::ChecksumMismatch))
    );

    // Truncation di trailler / header.
    assert_eq!(
        decode_alert_tcmp(&frame[..written - 1]),
        Err(EdgeError::Wire(WireError::Truncated))
    );
    assert_eq!(
        decode_alert_tcmp(&frame[..10]),
        Err(EdgeError::Wire(WireError::Truncated))
    );

    // Payload alert malformed (versi salah / reserved bukan nol / ukuran salah).
    let mut payload = [0u8; ALERT_PAYLOAD_LEN];
    encode_alert_payload(&alert, &mut payload);
    let mut bad_payload = payload;
    bad_payload[0] = 2;
    assert_eq!(
        decode_alert_payload(&bad_payload),
        Err(EdgeError::MalformedPayload)
    );
    let mut bad_reserved = payload;
    bad_reserved[1] = 1;
    assert_eq!(
        decode_alert_payload(&bad_reserved),
        Err(EdgeError::MalformedPayload)
    );
    assert_eq!(
        decode_alert_payload(&payload[..ALERT_PAYLOAD_LEN - 1]),
        Err(EdgeError::MalformedPayload)
    );

    // Frame TCMP valid tapi payload_type salah.
    let wrong_type = TcmpEnvelope {
        version: TCMP_VERSION,
        kind: TcmpKind::Event,
        priority: 1,
        message_id: 9,
        correlation_id: 0,
        timestamp_ms: 1,
        from_agent: 1,
        from_module: 1,
        from_node: 1,
        to_agent: 1,
        to_module: 0,
        to_node: 0,
        goal_id: 0,
        deadline_ms: 100,
        payload_type: ALERT_PAYLOAD_TYPE + 1,
        payload: &payload,
    };
    let mut other = [0u8; 128];
    let n = encode_tcmp(&wrong_type, &mut other).unwrap();
    assert_eq!(
        decode_alert_tcmp(&other[..n]),
        Err(EdgeError::UnexpectedPayloadType)
    );

    // Jenis TCMP salah.
    let wrong_kind = TcmpEnvelope {
        kind: TcmpKind::Request,
        ..wrong_type
    };
    let n = encode_tcmp(&wrong_kind, &mut other).unwrap();
    assert_eq!(
        decode_alert_tcmp(&other[..n]),
        Err(EdgeError::UnexpectedKind)
    );

    // Kind benar tapi payload terlalu pendek.
    let short_payload = TcmpEnvelope {
        kind: TcmpKind::Event,
        payload_type: ALERT_PAYLOAD_TYPE,
        payload: &[1, 0, 0],
        ..wrong_type
    };
    let n = encode_tcmp(&short_payload, &mut other).unwrap();
    assert_eq!(
        decode_alert_tcmp(&other[..n]),
        Err(EdgeError::MalformedPayload)
    );
}

#[test]
fn sleep_deadline_must_be_strictly_in_the_future() {
    assert_eq!(validate_wake_at(1000, 1000), Err(TarError::InvalidInput));
    assert_eq!(validate_wake_at(999, 1000), Err(TarError::InvalidInput));
    assert_eq!(validate_wake_at(1001, 1000), Ok(()));
    assert_eq!(
        SleepRequest::new(TimerId(1), 1000, 1000),
        Err(TarError::InvalidInput)
    );
    assert_eq!(
        SleepRequest::new(TimerId(1), 1, 1000),
        Err(TarError::InvalidInput)
    );
    let req = SleepRequest::new(TimerId(1), 2000, 1000).unwrap();
    assert_eq!(req.validate_at(1999), Ok(()));
    assert_eq!(req.validate_at(2000), Err(TarError::InvalidInput));
}

#[test]
fn trace_produces_two_alerts_and_expected_final_state() {
    let mut engine = ReflexEngine::new(trace_config()).unwrap();
    let mut alerts = Vec::new();
    let mut states = Vec::new();
    for sample in SAMPLE_TRACE_CD {
        let decision = engine.observe(sample);
        states.push(decision.state);
        if let Some(alert) = decision.alert {
            alerts.push(alert);
        }
    }
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].sample_cd, EXPECTED_ALERT_SAMPLES_CD[0]);
    assert_eq!(alerts[1].sample_cd, EXPECTED_ALERT_SAMPLES_CD[1]);
    assert_eq!(alerts[0].sequence, 1);
    assert_eq!(alerts[1].sequence, 2);
    assert_eq!(engine.state(), EXPECTED_FINAL_STATE);
    assert_eq!(states[0], ReflexState::Normal);
    assert_eq!(states[2], ReflexState::Alerted);
    assert_eq!(states[6], ReflexState::Alerted); // 28.10 masih di band
    assert_eq!(states[7], ReflexState::Normal); // 26.00 release
    assert_eq!(states[8], ReflexState::Alerted); // 30.00 exact threshold
    assert_eq!(engine.sample_count(), 10);
    assert_eq!(engine.alert_count(), 2);

    for (i, alert) in alerts.iter().enumerate() {
        let mut frame = [0u8; ALERT_FRAME_MAX_LEN];
        let meta = AlertMeta::edge_default((i + 1) as u64, 1_700_000_000_000 + i as u64);
        let n = encode_alert_tcmp(alert, &meta, &mut frame).unwrap();
        let (decoded, _) = decode_alert_tcmp(&frame[..n]).unwrap();
        assert_eq!(&decoded.alert, alert);
    }
}

#[test]
fn edge_state_roundtrip_and_malformed_buffer_rejected() {
    let state = EdgeState {
        reflex_state: ReflexState::Alerted,
        sample_count: 10,
        alert_count: 2,
        last_sample_cd: 3100,
        last_alert: Some(AlertEvent {
            sample_cd: 3000,
            threshold_cd: 3000,
            hysteresis_cd: 200,
            sequence: 2,
        }),
    };
    let bytes = state.encode();
    assert_eq!(bytes.len(), EDGE_STATE_LEN);
    assert_eq!(EdgeState::decode(&bytes).unwrap(), state);
    assert_eq!(EdgeState::decode(&[]).unwrap(), EdgeState::default());

    let mut bad_version = bytes;
    bad_version[0] = 9;
    assert_eq!(
        EdgeState::decode(&bad_version),
        Err(TarError::SerializationFailure)
    );
    let mut bad_state = bytes;
    bad_state[1] = 2;
    assert_eq!(
        EdgeState::decode(&bad_state),
        Err(TarError::SerializationFailure)
    );
    let mut bad_reserved = bytes;
    bad_reserved[22] = 1;
    assert_eq!(
        EdgeState::decode(&bad_reserved),
        Err(TarError::SerializationFailure)
    );
    assert_eq!(
        EdgeState::decode(&bytes[..EDGE_STATE_LEN - 1]),
        Err(TarError::SerializationFailure)
    );
}

#[test]
fn sleep_plan_picks_earliest_pending_timer_or_stays_awake() {
    let now = 10_000u64;
    let mut store: InMemoryStore<4, 4, 4, 64> = InMemoryStore::new();

    // Tidak ada timer -> StayAwake.
    assert_eq!(
        plan_sleep(&store, &[AgentId(1)], now).unwrap(),
        SleepPlan::StayAwake
    );

    let mut a1 = AgentRecord::new(AgentId(1), Lifecycle::Sleeping);
    a1.wake_timer_id = Some(TimerId(1));
    a1.wake_at_utc_ms = Some(now + 5_000);
    let mut a2 = AgentRecord::new(AgentId(2), Lifecycle::Sleeping);
    a2.wake_timer_id = Some(TimerId(2));
    a2.wake_at_utc_ms = Some(now + 3_000);
    let a3 = AgentRecord::new(AgentId(3), Lifecycle::Enabled);
    store.insert_agent(a1).unwrap();
    store.insert_agent(a2).unwrap();
    store.insert_agent(a3).unwrap();

    assert_eq!(
        plan_sleep(
            &store,
            &[AgentId(1), AgentId(2), AgentId(3), AgentId(99)],
            now
        )
        .unwrap(),
        SleepPlan::DeepSleep {
            wake_at_utc_ms: now + 3_000
        }
    );

    // Timer yang sudah jatuh tempo membuat node harus StayAwake untuk materialisasi.
    assert_eq!(
        plan_sleep(&store, &[AgentId(2)], now + 3_000).unwrap(),
        SleepPlan::StayAwake
    );
    assert_eq!(
        plan_sleep(&store, &[AgentId(99)], now).unwrap(),
        SleepPlan::StayAwake
    );
}

#[test]
fn edge_executor_trace_through_scheduler_with_wake_cycles() {
    let now0 = 1_000_000u64;
    let mut clock = FakeClock::new(now0);
    let mut store: InMemoryStore<2, 16, 4, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    let mut executor = EdgeExecutor::new(trace_config(), 5_000).unwrap();
    let mut scheduler: Scheduler<2> = Scheduler::new(3);
    let mut arena_buf = [0u8; 256];
    let mut seq = 0u64;

    for (i, sample) in SAMPLE_TRACE_CD.into_iter().enumerate() {
        seq += 1;
        let id = enqueue_sample(
            &mut store,
            AgentId(1),
            EventId(i as u64 + 1),
            seq,
            sample,
            clock.now_utc_ms(),
            IdempotencyKey(i as u64 + 1),
        )
        .unwrap();
        assert_eq!(id, EventId(i as u64 + 1));
        let mut arena = TurnArena::new(&mut arena_buf);
        let summary = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(summary.dispatches, 1, "sample index {i}");

        let agent = store.load_agent(AgentId(1)).unwrap();
        let state = EdgeState::from_agent_state(&agent.state).unwrap();
        assert_eq!(state.sample_count as usize, i + 1);

        if agent.lifecycle == Lifecycle::Sleeping {
            // Hanya dua crossing alert (30.40 dan 30.00) yang menjadwalkan SleepUntil.
            assert!(
                sample == 3040 || sample == 3000,
                "unexpected sleep at {sample}"
            );
            let wake_at = agent.wake_at_utc_ms.unwrap();
            assert_eq!(wake_at, clock.now_utc_ms() + 5_000);
            // Majukan waktu sampai timer jatuh tempo; Wake materialisasi -> Enabled.
            clock.advance_ms(5_000);
            let mut arena = TurnArena::new(&mut arena_buf);
            let wake_summary = scheduler
                .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
                .unwrap();
            assert_eq!(wake_summary.timers_materialized, 1);
            assert_eq!(wake_summary.dispatches, 1);
            let agent = store.load_agent(AgentId(1)).unwrap();
            assert_eq!(agent.lifecycle, Lifecycle::Enabled);
            assert_eq!(agent.wake_at_utc_ms, None);
        } else {
            assert_eq!(agent.lifecycle, Lifecycle::Enabled);
        }
    }

    let agent = store.load_agent(AgentId(1)).unwrap();
    let state = EdgeState::from_agent_state(&agent.state).unwrap();
    assert_eq!(state.sample_count, 10);
    assert_eq!(state.alert_count, 2);
    assert_eq!(state.reflex_state, EXPECTED_FINAL_STATE);
    assert_eq!(state.last_alert.unwrap().sequence, 2);
    assert_eq!(state.last_alert.unwrap().sample_cd, 3000);
}

#[test]
fn durable_sleep_until_timer_survives_store_restart_and_wakes_on_time() {
    let path = temp_wal("restart");
    let t0 = 1_700_000_000_000u64;
    let sleep_ms = 5_000u64;

    // Boot pertama: sampel panas memicu alert dan SleepUntil.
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
        let mut executor = EdgeExecutor::new(trace_config(), sleep_ms).unwrap();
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
        assert!(agent.wake_timer_id.is_some());
        let state = EdgeState::from_agent_state(&agent.state).unwrap();
        assert_eq!(state.alert_count, 1);
        assert_eq!(state.reflex_state, ReflexState::Alerted);
    }

    // "Restart": buka ulang WAL yang sama; state timer dan agen harus pulih.
    {
        let mut store: WalStore<256> = WalStore::open(&path, true).unwrap();
        let agent = store.load_agent(AgentId(1)).unwrap();
        assert_eq!(agent.lifecycle, Lifecycle::Sleeping);
        assert_eq!(agent.wake_at_utc_ms, Some(t0 + sleep_ms));
        assert_eq!(
            plan_sleep(&store, &[AgentId(1)], t0 + 1).unwrap(),
            SleepPlan::DeepSleep {
                wake_at_utc_ms: t0 + sleep_ms
            }
        );

        let mut executor = EdgeExecutor::new(trace_config(), sleep_ms).unwrap();
        let mut scheduler: Scheduler<4> = Scheduler::new(3);
        let mut arena_buf = [0u8; 512];

        // 1 ms sebelum jatuh tempo: tidak ada Wake yang dimaterialisasi.
        let mut clock = FakeClock::new(t0 + sleep_ms - 1);
        let mut arena = TurnArena::new(&mut arena_buf);
        let early = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(early.timers_materialized, 0);
        assert_eq!(early.dispatches, 0);
        assert!(early.idle);

        // Tepat jatuh tempo: timer menjadi event Wake dan turn selesai.
        clock.advance_ms(1);
        let mut arena = TurnArena::new(&mut arena_buf);
        let due = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .unwrap();
        assert_eq!(due.timers_materialized, 1);
        assert_eq!(due.dispatches, 1);
        assert!(due.idle);

        let agent = store.load_agent(AgentId(1)).unwrap();
        assert_eq!(agent.lifecycle, Lifecycle::Enabled);
        assert_eq!(agent.wake_at_utc_ms, None);
        let state = EdgeState::from_agent_state(&agent.state).unwrap();
        assert_eq!(state.alert_count, 1);
        assert_eq!(state.sample_count, 1);
        assert_eq!(state.reflex_state, ReflexState::Alerted);
    }

    cleanup_wal(&path);
}

#[test]
fn capacity_limits_return_errors_instead_of_silent_drops() {
    // Kapasitas event penuh -> CapacityExceeded, event pertama tetap ada.
    let mut tiny: InMemoryStore<1, 1, 1, 16> = InMemoryStore::new();
    tiny.insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    let first = enqueue_sample(
        &mut tiny,
        AgentId(1),
        EventId(1),
        1,
        2200,
        1000,
        IdempotencyKey(1),
    )
    .unwrap();
    assert_eq!(first, EventId(1));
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

    // Idempotensi: kunci sama mengembalikan EventId lama, bukan duplikat.
    let duplicate = enqueue_sample(
        &mut tiny,
        AgentId(1),
        EventId(1),
        1,
        2200,
        1000,
        IdempotencyKey(1),
    )
    .unwrap();
    assert_eq!(duplicate, EventId(1));

    // Payload terlalu kecil untuk sampel i16 -> CapacityExceeded.
    let mut small_payload: InMemoryStore<1, 1, 1, 1> = InMemoryStore::new();
    small_payload
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    assert_eq!(
        enqueue_sample(
            &mut small_payload,
            AgentId(1),
            EventId(1),
            1,
            3040,
            1000,
            IdempotencyKey(1),
        ),
        Err(TarError::CapacityExceeded)
    );

    // Payload event bukan 2 byte -> turn gagal eksplisit, tidak panic.
    let mut store: InMemoryStore<1, 2, 1, 16> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    store
        .enqueue_event(EventEnvelope {
            event_id: EventId(5),
            agent_id: AgentId(1),
            kind: EventKind::Input,
            schema_version: 1,
            enqueue_seq: 1,
            created_utc_ms: 1000,
            not_before_utc_ms: None,
            idempotency_key: IdempotencyKey(5),
            payload: FixedBuf::from_slice(&[9]).unwrap(),
            attempt_count: 0,
            state: tar_core::DeliveryState::Pending,
        })
        .unwrap();
    let clock = FakeClock::new(1000);
    let mut executor = EdgeExecutor::new(trace_config(), 0).unwrap();
    let mut scheduler: Scheduler<1> = Scheduler::new(1);
    let mut arena_buf = [0u8; 64];
    let mut arena = TurnArena::new(&mut arena_buf);
    scheduler
        .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 2)
        .unwrap();
    // Event gagal non-retryable -> langsung DeadLettered.
    assert_eq!(
        store.get_event(EventId(5)).unwrap().state,
        tar_core::DeliveryState::DeadLettered
    );
}

#[test]
fn edge_state_fits_inside_mcu_payload_budget_and_timer_ids_are_domain_tagged() {
    let mut store: InMemoryStore<1, 4, 1, 32> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    let clock = FakeClock::new(5000);
    let mut executor = EdgeExecutor::new(trace_config(), 1000).unwrap();
    let mut scheduler: Scheduler<1> = Scheduler::new(2);
    let mut arena_buf = [0u8; 64];
    enqueue_sample(
        &mut store,
        AgentId(1),
        EventId(1),
        1,
        3500,
        5000,
        IdempotencyKey(1),
    )
    .unwrap();
    let mut arena = TurnArena::new(&mut arena_buf);
    scheduler
        .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 2)
        .unwrap();
    let agent = store.load_agent(AgentId(1)).unwrap();
    assert_eq!(agent.lifecycle, Lifecycle::Sleeping);
    let timer_id = agent.wake_timer_id.unwrap();
    assert_eq!(
        timer_id.0 & tar_edge_c3::EDGE_TIMER_DOMAIN,
        tar_edge_c3::EDGE_TIMER_DOMAIN
    );
    assert_eq!(agent.wake_at_utc_ms, Some(6000));
    // MAX_PAYLOAD=32 masih memuat state edge 24 byte.
    assert!(agent.state.len() >= EDGE_STATE_LEN);
}
