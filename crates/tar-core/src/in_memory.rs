//! Implementasi referensi `InMemoryStore` dan `FakeClock` zero-heap (`no_std`).
//! Digunakan untuk pengujian deterministik dan simulasi sebelum adapter Flash/WAL siap.

use crate::store::{
    AgentRecord, Clock, EventEnvelope, PersistentStore, TimerRecord, TurnCommit,
};
use crate::types::{
    AgentId, DeliveryState, EventId, EventKind, FixedBuf, Lifecycle, TarError,
};

/// Jam deterministik untuk pengujian tanpa `std::time`.
#[derive(Copy, Clone, Debug)]
pub struct FakeClock {
    utc_ms: u64,
    mono_ms: u64,
}

impl FakeClock {
    pub const fn new(utc_ms: u64) -> Self {
        Self { utc_ms, mono_ms: 0 }
    }

    /// Memajukan waktu UTC dan monotonik secara bersamaan.
    pub fn advance_ms(&mut self, delta: u64) {
        self.utc_ms = self.utc_ms.saturating_add(delta);
        self.mono_ms = self.mono_ms.saturating_add(delta);
    }
}

impl Clock for FakeClock {
    fn now_utc_ms(&self) -> u64 {
        self.utc_ms
    }

    fn monotonic_ms(&self) -> u64 {
        self.mono_ms
    }
}

/// Store in-memory berkapasitas statis (zero-heap, zero-unsafe).
pub struct InMemoryStore<
    const MAX_AGENTS: usize,
    const MAX_EVENTS: usize,
    const MAX_TIMERS: usize,
    const MAX_PAYLOAD: usize,
> {
    agents: [Option<AgentRecord<MAX_PAYLOAD>>; MAX_AGENTS],
    events: [Option<EventEnvelope<MAX_PAYLOAD>>; MAX_EVENTS],
    timers: [Option<TimerRecord>; MAX_TIMERS],
    next_wake_event_id: u64,
    next_wake_seq: u64,
}

impl<
        const MAX_AGENTS: usize,
        const MAX_EVENTS: usize,
        const MAX_TIMERS: usize,
        const MAX_PAYLOAD: usize,
    > InMemoryStore<MAX_AGENTS, MAX_EVENTS, MAX_TIMERS, MAX_PAYLOAD>
{
    pub const fn new() -> Self {
        Self {
            agents: [const { None }; MAX_AGENTS],
            events: [const { None }; MAX_EVENTS],
            timers: [const { None }; MAX_TIMERS],
            next_wake_event_id: 9_000_000,
            next_wake_seq: 9_000_000,
        }
    }

    /// Mendaftarkan atau mengganti definisi agen awal.
    pub fn insert_agent(&mut self, record: AgentRecord<MAX_PAYLOAD>) -> Result<(), TarError> {
        for slot in self.agents.iter_mut().flatten() {
            if slot.agent_id == record.agent_id {
                *slot = record;
                return Ok(());
            }
        }
        for slot in &mut self.agents {
            if slot.is_none() {
                *slot = Some(record);
                return Ok(());
            }
        }
        Err(TarError::CapacityExceeded)
    }

    /// Mengambil status event berdasarkan ID (berguna untuk verifikasi test).
    pub fn get_event(&self, event_id: EventId) -> Option<&EventEnvelope<MAX_PAYLOAD>> {
        self.events
            .iter()
            .flatten()
            .find(|e| e.event_id == event_id)
    }

    /// Mengosongkan slot event yang sudah `Completed` atau `DeadLettered` (kompaksi ringan).
    pub fn compact_finished_events(&mut self) -> usize {
        let mut removed = 0;
        for slot in &mut self.events {
            if matches!(
                slot.as_ref().map(|e| e.state),
                Some(DeliveryState::Completed | DeliveryState::DeadLettered)
            ) {
                *slot = None;
                removed += 1;
            }
        }
        removed
    }

    fn find_agent_mut(&mut self, agent_id: AgentId) -> Option<&mut AgentRecord<MAX_PAYLOAD>> {
        self.agents
            .iter_mut()
            .flatten()
            .find(|a| a.agent_id == agent_id)
    }
}

impl<
        const MAX_AGENTS: usize,
        const MAX_EVENTS: usize,
        const MAX_TIMERS: usize,
        const MAX_PAYLOAD: usize,
    > Default for InMemoryStore<MAX_AGENTS, MAX_EVENTS, MAX_TIMERS, MAX_PAYLOAD>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<
        const MAX_AGENTS: usize,
        const MAX_EVENTS: usize,
        const MAX_TIMERS: usize,
        const MAX_PAYLOAD: usize,
    > PersistentStore<MAX_PAYLOAD>
    for InMemoryStore<MAX_AGENTS, MAX_EVENTS, MAX_TIMERS, MAX_PAYLOAD>
{
    fn load_agent(&self, agent_id: AgentId) -> Result<AgentRecord<MAX_PAYLOAD>, TarError> {
        self.agents
            .iter()
            .flatten()
            .find(|a| a.agent_id == agent_id)
            .copied()
            .ok_or(TarError::NotFound)
    }

    fn enqueue_event(&mut self, event: EventEnvelope<MAX_PAYLOAD>) -> Result<EventId, TarError> {
        // Idempotensi berdasarkan `idempotency_key` (TAR-0 §3.3).
        for existing in self.events.iter().flatten() {
            if existing.idempotency_key == event.idempotency_key {
                return Ok(existing.event_id);
            }
        }

        // Validasi target agen ada sebelum menerima event.
        let agent_lifecycle = self.load_agent(event.agent_id)?.lifecycle;
        if matches!(agent_lifecycle, Lifecycle::Archived) {
            return Err(TarError::PermissionDenied);
        }

        let mut inserted = false;
        for slot in &mut self.events {
            if slot.is_none() {
                *slot = Some(event);
                inserted = true;
                break;
            }
        }
        if !inserted {
            return Err(TarError::CapacityExceeded);
        }

        // Transisi otomatis WaitingForEvent -> Enabled (atau Sleeping -> Enabled untuk Wake).
        if let Some(agent) = self.find_agent_mut(event.agent_id) {
            if agent.lifecycle == Lifecycle::WaitingForEvent
                || (agent.lifecycle == Lifecycle::Sleeping && event.kind == EventKind::Wake)
            {
                agent.lifecycle = Lifecycle::Enabled;
                agent.wake_timer_id = None;
                agent.wake_at_utc_ms = None;
            }
        }

        Ok(event.event_id)
    }

    fn next_pending_event(
        &self,
        agent_id: AgentId,
        now_utc_ms: u64,
    ) -> Option<EventEnvelope<MAX_PAYLOAD>> {
        self.events
            .iter()
            .flatten()
            .filter(|e| {
                e.agent_id == agent_id
                    && e.state == DeliveryState::Pending
                    && e.not_before_utc_ms.map_or(true, |nb| nb <= now_utc_ms)
            })
            .min_by_key(|e| e.enqueue_seq)
            .copied()
    }

    fn collect_ready_agents(&self, now_utc_ms: u64, out: &mut [AgentId]) -> usize {
        let mut n = 0;
        for agent in self.agents.iter().flatten() {
            if n >= out.len() {
                break;
            }
            if agent.lifecycle.is_dispatchable()
                && self.next_pending_event(agent.agent_id, now_utc_ms).is_some()
            {
                out[n] = agent.agent_id;
                n += 1;
            }
        }
        n
    }

    fn materialize_due_timers(&mut self, now_utc_ms: u64) -> Result<usize, TarError> {
        let mut due_indices = [0usize; MAX_TIMERS];
        let mut due_count = 0;
        for (i, slot) in self.timers.iter().enumerate() {
            if let Some(timer) = slot {
                if timer.active && !timer.delivered && timer.wake_at_utc_ms <= now_utc_ms {
                    due_indices[due_count] = i;
                    due_count += 1;
                }
            }
        }

        let mut materialized = 0;
        for &idx in &due_indices[..due_count] {
            let timer = match self.timers[idx] {
                Some(t) => t,
                None => continue,
            };

            let wake_event = EventEnvelope {
                event_id: EventId(self.next_wake_event_id),
                agent_id: timer.agent_id,
                kind: EventKind::Wake,
                schema_version: 1,
                enqueue_seq: self.next_wake_seq,
                created_utc_ms: now_utc_ms,
                not_before_utc_ms: None,
                idempotency_key: timer.idempotency_key,
                payload: FixedBuf::new(),
                attempt_count: 0,
                state: DeliveryState::Pending,
            };
            self.next_wake_event_id = self.next_wake_event_id.saturating_add(1);
            self.next_wake_seq = self.next_wake_seq.saturating_add(1);

            self.enqueue_event(wake_event)?;
            if let Some(slot) = self.timers[idx].as_mut() {
                slot.delivered = true;
                slot.active = false;
            }
            materialized += 1;
        }
        Ok(materialized)
    }

    fn commit_turn(&mut self, commit: TurnCommit<MAX_PAYLOAD>) -> Result<(), TarError> {
        // 1. Verifikasi revisi state sebelum mutasi apa pun (anti stale-write).
        let current_rev = self.load_agent(commit.agent_id)?.state_rev;
        if current_rev != commit.expected_state_rev {
            return Err(TarError::StaleRevision);
        }

        // 2. Pastikan slot tersedia jika ada continuation event atau timer baru.
        if commit.continuation_event.is_some()
            && !self.events.iter().any(|s| s.is_none())
        {
            return Err(TarError::CapacityExceeded);
        }
        if commit.schedule_timer.is_some()
            && !self.timers.iter().any(|s| s.is_none())
        {
            return Err(TarError::CapacityExceeded);
        }

        // 3. Tandai event sumber sebagai Completed.
        let mut found_event = false;
        for ev in self.events.iter_mut().flatten() {
            if ev.event_id == commit.source_event_id {
                ev.state = DeliveryState::Completed;
                found_event = true;
                break;
            }
        }
        if !found_event {
            return Err(TarError::NotFound);
        }

        // 4. Perbarui state agen & metadata wake timer.
        if let Some(agent) = self.find_agent_mut(commit.agent_id) {
            agent.state_rev = commit.new_state_rev;
            agent.lifecycle = commit.next_lifecycle;
            agent.state = commit.next_state;
            if let Some(timer) = commit.schedule_timer {
                agent.wake_timer_id = Some(timer.timer_id);
                agent.wake_at_utc_ms = Some(timer.wake_at_utc_ms);
            } else {
                agent.wake_timer_id = None;
                agent.wake_at_utc_ms = None;
            }
        }

        // 5. Simpan continuation event & timer secara logis satu transaksi.
        if let Some(cont) = commit.continuation_event {
            for slot in &mut self.events {
                if slot.is_none() {
                    *slot = Some(cont);
                    break;
                }
            }
        }
        if let Some(timer) = commit.schedule_timer {
            for slot in &mut self.timers {
                if slot.is_none() {
                    *slot = Some(timer);
                    break;
                }
            }
        }

        Ok(())
    }

    fn record_event_failure(
        &mut self,
        agent_id: AgentId,
        event_id: EventId,
        max_attempts: u8,
        fault_on_dead_letter: bool,
    ) -> Result<DeliveryState, TarError> {
        let mut next_state = DeliveryState::Pending;
        let mut found = false;
        for ev in self.events.iter_mut().flatten() {
            if ev.event_id == event_id {
                ev.attempt_count = ev.attempt_count.saturating_add(1);
                if ev.attempt_count >= max_attempts {
                    ev.state = DeliveryState::DeadLettered;
                    next_state = DeliveryState::DeadLettered;
                }
                found = true;
                break;
            }
        }
        if !found {
            return Err(TarError::NotFound);
        }
        if next_state == DeliveryState::DeadLettered && fault_on_dead_letter {
            if let Some(agent) = self.find_agent_mut(agent_id) {
                agent.lifecycle = Lifecycle::Faulted;
            }
        }
        Ok(next_state)
    }
}
