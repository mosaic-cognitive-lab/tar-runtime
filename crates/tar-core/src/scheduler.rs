//! Scheduler kooperatif satu thread (*single-threaded round-robin*) sesuai `TAR-0` §5.

use crate::memory::TurnArena;
use crate::queue::BoundedRing;
use crate::store::{
    AgentRecord, Clock, EventEnvelope, PersistentStore, TimerRecord, ToolDescriptor, TurnCommit,
};
use crate::types::{
    AgentId, CapabilityId, DeliveryState, EventId, EventKind, FixedBuf, IdempotencyKey, Lifecycle,
    Revision, TarError, TimerId, TurnBudget, TurnId,
};

/// Registri kapabilitas statis (tanpa refleksi / plugin dinamis).
pub trait ToolRegistry {
    /// Mencari deskriptor tool yang terdaftar.
    fn descriptor(&self, id: CapabilityId) -> Option<ToolDescriptor>;

    /// Memeriksa keberadaan tool sekaligus allowlist agen.
    fn authorize<const MAX_PAYLOAD: usize>(
        &self,
        agent: &AgentRecord<MAX_PAYLOAD>,
        id: CapabilityId,
    ) -> Result<ToolDescriptor, TarError> {
        let desc = self.descriptor(id).ok_or(TarError::NotFound)?;
        if !agent.has_capability(id) {
            return Err(TarError::PermissionDenied);
        }
        Ok(desc)
    }
}

/// Hasil eksplisit dari satu giliran eksekusi (*turn*) sesuai `TAR-0` §6.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum TurnOutcome<const MAX_PAYLOAD: usize> {
    Completed {
        next_state: FixedBuf<MAX_PAYLOAD>,
    },
    Yielded {
        next_state: FixedBuf<MAX_PAYLOAD>,
        continuation_payload: FixedBuf<MAX_PAYLOAD>,
    },
    SleepUntil {
        next_state: FixedBuf<MAX_PAYLOAD>,
        timer_id: TimerId,
        wake_at_utc_ms: u64,
    },
    WaitingForEvent {
        next_state: FixedBuf<MAX_PAYLOAD>,
    },
    Failed {
        error: TarError,
        retryable: bool,
    },
}

/// Kontrak eksekutor agen: menjalankan 1 turn berbatas & mengembalikan usulan perubahan state.
/// Eksekutor tidak menulis langsung ke `PersistentStore`.
pub trait AgentExecutor<const MAX_PAYLOAD: usize> {
    fn execute_turn(
        &mut self,
        agent: &AgentRecord<MAX_PAYLOAD>,
        event: &EventEnvelope<MAX_PAYLOAD>,
        turn_id: TurnId,
        budget: TurnBudget,
        arena: &mut TurnArena<'_>,
        clock: &dyn Clock,
    ) -> TurnOutcome<MAX_PAYLOAD>;
}

/// Ringkasan hasil panggilan [`Scheduler::pump`].
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct PumpSummary {
    pub dispatches: usize,
    pub timers_materialized: usize,
    pub idle: bool,
    pub budget_exhausted: bool,
}

/// Scheduler kooperatif deterministik: FIFO per agen, round-robin lintas agen.
pub struct Scheduler<const MAX_AGENTS: usize> {
    ready: BoundedRing<AgentId, MAX_AGENTS>,
    next_turn_id: u64,
    next_event_id: u64,
    next_seq: u64,
    max_attempts: u8,
}

impl<const MAX_AGENTS: usize> Scheduler<MAX_AGENTS> {
    /// Membuat scheduler baru dengan batas percobaan ulang event (`max_attempts`).
    pub const fn new(max_attempts: u8) -> Self {
        Self {
            ready: BoundedRing::new(),
            next_turn_id: 1,
            next_event_id: 1_000_000,
            next_seq: 1_000_000,
            max_attempts: if max_attempts == 0 { 1 } else { max_attempts },
        }
    }

    /// Menjalankan paling banyak `max_dispatches` turn secara kooperatif (ramah WDT MCU).
    #[allow(clippy::too_many_arguments)]
    pub fn pump<const MAX_PAYLOAD: usize, S, E>(
        &mut self,
        store: &mut S,
        executor: &mut E,
        clock: &dyn Clock,
        arena: &mut TurnArena<'_>,
        budget: TurnBudget,
        max_dispatches: usize,
    ) -> Result<PumpSummary, TarError>
    where
        S: PersistentStore<MAX_PAYLOAD>,
        E: AgentExecutor<MAX_PAYLOAD>,
    {
        let now = clock.now_utc_ms();
        let timers_materialized = store.materialize_due_timers(now)?;

        // Sinkronisasi agen Enabled yang punya event pending ke antrean round-robin.
        let mut discovered = [AgentId(0); MAX_AGENTS];
        let count = store.collect_ready_agents(now, &mut discovered);
        for &agent_id in &discovered[..count] {
            if !self.ready.contains(&agent_id) {
                let _ = self.ready.push(agent_id);
            }
        }

        let mut dispatches = 0;
        while dispatches < max_dispatches {
            let Some(agent_id) = self.ready.pop() else {
                return Ok(PumpSummary {
                    dispatches,
                    timers_materialized,
                    idle: true,
                    budget_exhausted: false,
                });
            };

            let Ok(agent) = store.load_agent(agent_id) else {
                continue;
            };
            if !agent.lifecycle.is_dispatchable() {
                continue;
            }
            let Some(event) = store.next_pending_event(agent_id, clock.now_utc_ms()) else {
                continue;
            };

            let turn_id = TurnId(self.next_turn_id);
            self.next_turn_id = self.next_turn_id.saturating_add(1);

            let outcome = executor.execute_turn(&agent, &event, turn_id, budget, arena, clock);
            // Invarian TAR-0 §9 & MEMORY-MODEL: arena wajib di-reset pada setiap outcome.
            arena.reset();

            let next_rev = Revision(agent.state_rev.0.saturating_add(1));
            match outcome {
                TurnOutcome::Completed { next_state } => {
                    store.commit_turn(TurnCommit {
                        agent_id,
                        turn_id,
                        definition_rev: agent.definition_rev,
                        expected_state_rev: agent.state_rev,
                        new_state_rev: next_rev,
                        source_event_id: event.event_id,
                        next_lifecycle: Lifecycle::Enabled,
                        next_state,
                        continuation_event: None,
                        schedule_timer: None,
                    })?;
                }
                TurnOutcome::Yielded {
                    next_state,
                    continuation_payload,
                } => {
                    let cont_id = EventId(self.next_event_id);
                    let seq = self.next_seq;
                    self.next_event_id = self.next_event_id.saturating_add(1);
                    self.next_seq = self.next_seq.saturating_add(1);
                    let cont = EventEnvelope {
                        event_id: cont_id,
                        agent_id,
                        kind: EventKind::Continuation,
                        schema_version: event.schema_version,
                        enqueue_seq: seq,
                        created_utc_ms: clock.now_utc_ms(),
                        not_before_utc_ms: None,
                        idempotency_key: IdempotencyKey(turn_id.0 ^ 0x434F_4E54_0000_0000),
                        payload: continuation_payload,
                        attempt_count: 0,
                        state: DeliveryState::Pending,
                    };
                    store.commit_turn(TurnCommit {
                        agent_id,
                        turn_id,
                        definition_rev: agent.definition_rev,
                        expected_state_rev: agent.state_rev,
                        new_state_rev: next_rev,
                        source_event_id: event.event_id,
                        next_lifecycle: Lifecycle::Enabled,
                        next_state,
                        continuation_event: Some(cont),
                        schedule_timer: None,
                    })?;
                }
                TurnOutcome::SleepUntil {
                    next_state,
                    timer_id,
                    wake_at_utc_ms,
                } => {
                    let timer = TimerRecord {
                        timer_id,
                        agent_id,
                        wake_at_utc_ms,
                        agent_state_rev: next_rev,
                        idempotency_key: IdempotencyKey(timer_id.0 ^ 0x5741_4B45_0000_0000),
                        active: true,
                        delivered: false,
                    };
                    store.commit_turn(TurnCommit {
                        agent_id,
                        turn_id,
                        definition_rev: agent.definition_rev,
                        expected_state_rev: agent.state_rev,
                        new_state_rev: next_rev,
                        source_event_id: event.event_id,
                        next_lifecycle: Lifecycle::Sleeping,
                        next_state,
                        continuation_event: None,
                        schedule_timer: Some(timer),
                    })?;
                }
                TurnOutcome::WaitingForEvent { next_state } => {
                    store.commit_turn(TurnCommit {
                        agent_id,
                        turn_id,
                        definition_rev: agent.definition_rev,
                        expected_state_rev: agent.state_rev,
                        new_state_rev: next_rev,
                        source_event_id: event.event_id,
                        next_lifecycle: Lifecycle::WaitingForEvent,
                        next_state,
                        continuation_event: None,
                        schedule_timer: None,
                    })?;
                }
                TurnOutcome::Failed {
                    error: _,
                    retryable,
                } => {
                    let limit = if retryable { self.max_attempts } else { 1 };
                    let _ = store.record_event_failure(agent_id, event.event_id, limit, !retryable)?;
                }
            }

            dispatches += 1;

            // Kembalikan agen ke belakang antrean bila masih Enabled dan punya event siap.
            if let Ok(updated) = store.load_agent(agent_id) {
                if updated.lifecycle.is_dispatchable()
                    && store
                        .next_pending_event(agent_id, clock.now_utc_ms())
                        .is_some()
                    && !self.ready.contains(&agent_id)
                {
                    let _ = self.ready.push(agent_id);
                }
            }
        }

        let idle = self.ready.is_empty();
        Ok(PumpSummary {
            dispatches,
            timers_materialized,
            idle,
            budget_exhausted: !idle,
        })
    }
}
