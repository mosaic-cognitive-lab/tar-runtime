use tar_core::{
    AgentExecutor, AgentId, AgentRecord, CapabilityId, Clock, DeliveryState, EventEnvelope,
    EventId, EventKind, FakeClock, FixedBuf, IdempotencyKey, Lifecycle, PersistentStore, Revision,
    Scheduler, TarError, TimerId, ToolDescriptor, ToolRegistry, TurnArena, TurnBudget, TurnCommit,
    TurnId, TurnOutcome, InMemoryStore,
};

const BUDGET: TurnBudget = TurnBudget {
    max_steps: 10,
    max_tool_calls: 2,
    max_output_bytes: 64,
    max_scratch_bytes: 256,
};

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

struct RecordingExecutor {
    order: [u64; 16],
    count: usize,
}

impl RecordingExecutor {
    const fn new() -> Self {
        Self {
            order: [0; 16],
            count: 0,
        }
    }
}

impl AgentExecutor<64> for RecordingExecutor {
    fn execute_turn(
        &mut self,
        agent: &AgentRecord<64>,
        event: &EventEnvelope<64>,
        _turn_id: TurnId,
        _budget: TurnBudget,
        arena: &mut TurnArena<'_>,
        _clock: &dyn Clock,
    ) -> TurnOutcome<64> {
        let scratch = arena.copy_slice(event.payload.as_slice()).unwrap();
        if self.count < self.order.len() {
            self.order[self.count] = agent.agent_id.0;
            self.count += 1;
        }
        let next = FixedBuf::from_slice(scratch).unwrap();
        TurnOutcome::Completed { next_state: next }
    }
}

#[test]
fn round_robin_fairness_and_arena_reset() {
    let mut store: InMemoryStore<4, 16, 4, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    store
        .insert_agent(AgentRecord::new(AgentId(2), Lifecycle::Enabled))
        .unwrap();

    store.enqueue_event(make_event(1, 1, 1, 101, b"a1")).unwrap();
    store.enqueue_event(make_event(2, 1, 2, 102, b"a2")).unwrap();
    store.enqueue_event(make_event(3, 2, 3, 201, b"b1")).unwrap();
    store.enqueue_event(make_event(4, 2, 4, 202, b"b2")).unwrap();

    let clock = FakeClock::new(1_000);
    let mut arena_mem = [0u8; 256];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<4> = Scheduler::new(3);
    let mut exec = RecordingExecutor::new();

    let summary = sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 10)
        .unwrap();

    assert_eq!(summary.dispatches, 4);
    assert!(summary.idle);
    assert_eq!(&exec.order[..4], &[1, 2, 1, 2]);
    assert_eq!(arena.used(), 0);
}

#[test]
fn duplicate_idempotency_key_returns_existing_event() {
    let mut store: InMemoryStore<2, 4, 2, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();

    let first = store.enqueue_event(make_event(10, 1, 1, 999, b"hi")).unwrap();
    let dup = store.enqueue_event(make_event(11, 1, 2, 999, b"hi")).unwrap();

    assert_eq!(first, EventId(10));
    assert_eq!(dup, EventId(10));
    assert!(store.get_event(EventId(11)).is_none());
}

#[test]
fn sleep_until_and_wake_timer_survive_without_stack() {
    struct SleepThenFinish;
    impl AgentExecutor<64> for SleepThenFinish {
        fn execute_turn(
            &mut self,
            _agent: &AgentRecord<64>,
            event: &EventEnvelope<64>,
            _turn_id: TurnId,
            _budget: TurnBudget,
            arena: &mut TurnArena<'_>,
            clock: &dyn Clock,
        ) -> TurnOutcome<64> {
            let _ = arena.alloc_slice(16).unwrap();
            if event.kind == EventKind::Input {
                TurnOutcome::SleepUntil {
                    next_state: FixedBuf::from_slice(b"sleeping").unwrap(),
                    timer_id: TimerId(42),
                    wake_at_utc_ms: clock.now_utc_ms() + 5_000,
                }
            } else {
                TurnOutcome::Completed {
                    next_state: FixedBuf::from_slice(b"awake_done").unwrap(),
                }
            }
        }
    }

    let mut store: InMemoryStore<2, 8, 4, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(7), Lifecycle::Enabled))
        .unwrap();
    store
        .enqueue_event(make_event(1, 7, 1, 701, b"go_sleep"))
        .unwrap();

    let mut clock = FakeClock::new(10_000);
    let mut arena_mem = [0u8; 128];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<2> = Scheduler::new(3);
    let mut exec = SleepThenFinish;

    sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
        .unwrap();
    assert_eq!(store.load_agent(AgentId(7)).unwrap().lifecycle, Lifecycle::Sleeping);
    assert_eq!(arena.used(), 0);

    // Sebelum deadline, tidak ada wake.
    clock.advance_ms(4_999);
    let s1 = sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
        .unwrap();
    assert_eq!(s1.dispatches, 0);
    assert_eq!(s1.timers_materialized, 0);

    // Tepat deadline, timer berubah menjadi event Wake dan agen selesai.
    clock.advance_ms(1);
    let s2 = sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
        .unwrap();
    assert_eq!(s2.timers_materialized, 1);
    assert_eq!(s2.dispatches, 1);
    let a = store.load_agent(AgentId(7)).unwrap();
    assert_eq!(a.lifecycle, Lifecycle::Enabled);
    assert_eq!(a.state.as_slice(), b"awake_done");
}

#[test]
fn yielded_continuation_and_waiting_for_event() {
    struct YieldWaitExec;
    impl AgentExecutor<64> for YieldWaitExec {
        fn execute_turn(
            &mut self,
            _agent: &AgentRecord<64>,
            event: &EventEnvelope<64>,
            _turn_id: TurnId,
            _budget: TurnBudget,
            _arena: &mut TurnArena<'_>,
            _clock: &dyn Clock,
        ) -> TurnOutcome<64> {
            match event.payload.as_slice() {
                b"step1" => TurnOutcome::Yielded {
                    next_state: FixedBuf::from_slice(b"half").unwrap(),
                    continuation_payload: FixedBuf::from_slice(b"step2").unwrap(),
                },
                b"step2" => TurnOutcome::WaitingForEvent {
                    next_state: FixedBuf::from_slice(b"waiting").unwrap(),
                },
                _ => TurnOutcome::Completed {
                    next_state: FixedBuf::from_slice(b"done").unwrap(),
                },
            }
        }
    }

    let mut store: InMemoryStore<2, 8, 2, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(3), Lifecycle::Enabled))
        .unwrap();
    store.enqueue_event(make_event(1, 3, 1, 301, b"step1")).unwrap();

    let clock = FakeClock::new(1_000);
    let mut arena_mem = [0u8; 128];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<2> = Scheduler::new(2);
    let mut exec = YieldWaitExec;

    let s1 = sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 1)
        .unwrap();
    assert_eq!(s1.dispatches, 1);
    assert!(s1.budget_exhausted);

    let s2 = sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
        .unwrap();
    assert_eq!(s2.dispatches, 1);
    assert_eq!(
        store.load_agent(AgentId(3)).unwrap().lifecycle,
        Lifecycle::WaitingForEvent
    );

    // Event baru otomatis membangunkan agen dari WaitingForEvent -> Enabled.
    store.enqueue_event(make_event(2, 3, 2, 302, b"resume")).unwrap();
    assert_eq!(
        store.load_agent(AgentId(3)).unwrap().lifecycle,
        Lifecycle::Enabled
    );
    sched
        .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 5)
        .unwrap();
    assert_eq!(store.load_agent(AgentId(3)).unwrap().state.as_slice(), b"done");
}

#[test]
fn stale_revision_and_queue_capacity_are_rejected_explicitly() {
    let mut store: InMemoryStore<2, 2, 2, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();
    store.enqueue_event(make_event(1, 1, 1, 11, b"e1")).unwrap();
    store.enqueue_event(make_event(2, 1, 2, 12, b"e2")).unwrap();

    assert_eq!(
        store.enqueue_event(make_event(3, 1, 3, 13, b"e3")),
        Err(TarError::CapacityExceeded)
    );

    let err = store.commit_turn(TurnCommit {
        agent_id: AgentId(1),
        turn_id: TurnId(1),
        definition_rev: Revision(1),
        expected_state_rev: Revision(99),
        new_state_rev: Revision(100),
        source_event_id: EventId(1),
        next_lifecycle: Lifecycle::Enabled,
        next_state: FixedBuf::new(),
        continuation_event: None,
        schedule_timer: None,
    });
    assert_eq!(err, Err(TarError::StaleRevision));
}

#[test]
fn steady_state_memory_across_1000_turns() {
    let mut store: InMemoryStore<1, 4, 2, 64> = InMemoryStore::new();
    store
        .insert_agent(AgentRecord::new(AgentId(1), Lifecycle::Enabled))
        .unwrap();

    let clock = FakeClock::new(1_000);
    let mut arena_mem = [0u8; 256];
    let mut arena = TurnArena::new(&mut arena_mem);
    let mut sched: Scheduler<1> = Scheduler::new(2);
    let mut exec = RecordingExecutor::new();

    let mut warmup_peak = 0;
    for i in 1..=1000u64 {
        store
            .enqueue_event(make_event(i, 1, i, i, b"tick1234"))
            .unwrap();
        sched
            .pump(&mut store, &mut exec, &clock, &mut arena, BUDGET, 1)
            .unwrap();
        store.compact_finished_events();
        assert_eq!(arena.used(), 0);
        if i == 16 {
            warmup_peak = arena.peak_used();
        }
        if i > 16 {
            assert_eq!(arena.peak_used(), warmup_peak);
        }
    }
    assert_eq!(warmup_peak, 8);
}

#[test]
fn static_tool_registry_enforces_allowlist() {
    struct StaticTools;
    impl ToolRegistry for StaticTools {
        fn descriptor(&self, id: CapabilityId) -> Option<ToolDescriptor> {
            match id.0 {
                1 => Some(ToolDescriptor {
                    id,
                    version: 1,
                    max_input_bytes: 32,
                    max_output_bytes: 32,
                    deadline_ms: 500,
                    idempotent: true,
                }),
                _ => None,
            }
        }
    }

    let mut agent: AgentRecord<64> = AgentRecord::new(AgentId(1), Lifecycle::Enabled);
    let tools = StaticTools;

    assert_eq!(
        tools.authorize(&agent, CapabilityId(99)),
        Err(TarError::NotFound)
    );
    assert_eq!(
        tools.authorize(&agent, CapabilityId(1)),
        Err(TarError::PermissionDenied)
    );
    agent.allow_capability(CapabilityId(1)).unwrap();
    assert!(tools.authorize(&agent, CapabilityId(1)).is_ok());
}
