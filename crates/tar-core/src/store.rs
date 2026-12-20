//! Trait abstraksi waktu, penyimpanan persisten (`CommitTurn`), dan record durabel TAR-0.

use crate::types::{
    AgentId, CapabilityId, DeliveryState, EventId, EventKind, FixedBuf, IdempotencyKey, Lifecycle,
    Revision, TarError, TimerId, TurnId, MAX_AGENT_CAPS,
};

/// Abstraksi jam agar `tar-core` berjalan identik di unit test, PC (`std`), dan MCU (`embassy-time`/RTC).
pub trait Clock {
    /// Waktu UTC dalam milidetik sejak epoch (untuk deadline persisten `SleepUntil`).
    fn now_utc_ms(&self) -> u64;
    /// Jam monotonik lokal dalam milidetik (untuk durasi/budget).
    fn monotonic_ms(&self) -> u64;
}

/// Record agen persisten sesuai `TAR-0` §3.1–3.2 (tanpa pointer/handle/stack).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct AgentRecord<const MAX_STATE: usize> {
    pub agent_id: AgentId,
    pub definition_rev: Revision,
    pub state_rev: Revision,
    pub state_schema_version: u16,
    pub lifecycle: Lifecycle,
    pub wake_timer_id: Option<TimerId>,
    pub wake_at_utc_ms: Option<u64>,
    pub allowed_caps: [Option<CapabilityId>; MAX_AGENT_CAPS],
    pub state: FixedBuf<MAX_STATE>,
}

impl<const MAX_STATE: usize> AgentRecord<MAX_STATE> {
    /// Membuat agen baru dengan allowlist kosong dan state kosong.
    pub fn new(agent_id: AgentId, lifecycle: Lifecycle) -> Self {
        Self {
            agent_id,
            definition_rev: Revision(1),
            state_rev: Revision(0),
            state_schema_version: 1,
            lifecycle,
            wake_timer_id: None,
            wake_at_utc_ms: None,
            allowed_caps: [None; MAX_AGENT_CAPS],
            state: FixedBuf::new(),
        }
    }

    /// Menambahkan kapabilitas ke allowlist agen secara statis.
    pub fn allow_capability(&mut self, cap: CapabilityId) -> Result<(), TarError> {
        for slot in &self.allowed_caps {
            if *slot == Some(cap) {
                return Ok(());
            }
        }
        for slot in &mut self.allowed_caps {
            if slot.is_none() {
                *slot = Some(cap);
                return Ok(());
            }
        }
        Err(TarError::CapacityExceeded)
    }

    /// Memeriksa apakah agen diizinkan memanggil kapabilitas tertentu.
    pub fn has_capability(&self, cap: CapabilityId) -> bool {
        self.allowed_caps.contains(&Some(cap))
    }
}

/// Amplop event durabel sesuai `TAR-0` §3.3.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct EventEnvelope<const MAX_PAYLOAD: usize> {
    pub event_id: EventId,
    pub agent_id: AgentId,
    pub kind: EventKind,
    pub schema_version: u16,
    pub enqueue_seq: u64,
    pub created_utc_ms: u64,
    pub not_before_utc_ms: Option<u64>,
    pub idempotency_key: IdempotencyKey,
    pub payload: FixedBuf<MAX_PAYLOAD>,
    pub attempt_count: u8,
    pub state: DeliveryState,
}

/// Record timer wake persisten sesuai `TAR-0` §3.4.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct TimerRecord {
    pub timer_id: TimerId,
    pub agent_id: AgentId,
    pub wake_at_utc_ms: u64,
    pub agent_state_rev: Revision,
    pub idempotency_key: IdempotencyKey,
    pub active: bool,
    pub delivered: bool,
}

/// Deskriptor kapabilitas/tool statis sesuai `TAR-0` §8.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ToolDescriptor {
    pub id: CapabilityId,
    pub version: u16,
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub deadline_ms: u32,
    pub idempotent: bool,
}

/// Usulan transaksi atomik `CommitTurn` sesuai `TAR-0` §7.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct TurnCommit<const MAX_STATE: usize> {
    pub agent_id: AgentId,
    pub turn_id: TurnId,
    pub definition_rev: Revision,
    pub expected_state_rev: Revision,
    pub new_state_rev: Revision,
    pub source_event_id: EventId,
    pub next_lifecycle: Lifecycle,
    pub next_state: FixedBuf<MAX_STATE>,
    pub continuation_event: Option<EventEnvelope<MAX_STATE>>,
    pub schedule_timer: Option<TimerRecord>,
}

/// Kontrak penyimpanan durabel (Host: WAL/SQLite, MCU: Flash `sequential-storage`).
pub trait PersistentStore<const MAX_PAYLOAD: usize> {
    /// Memuat snapshot agen saat ini.
    fn load_agent(&self, agent_id: AgentId) -> Result<AgentRecord<MAX_PAYLOAD>, TarError>;

    /// Mencatat event secara idempoten berdasarkan `idempotency_key`.
    /// Bila kunci sudah ada, mengembalikan `EventId` yang sudah tercatat tanpa duplikasi.
    fn enqueue_event(&mut self, event: EventEnvelope<MAX_PAYLOAD>) -> Result<EventId, TarError>;

    /// Mengambil event `Pending` tertua yang sudah jatuh tempo (`not_before_utc_ms <= now_utc_ms`).
    fn next_pending_event(
        &self,
        agent_id: AgentId,
        now_utc_ms: u64,
    ) -> Option<EventEnvelope<MAX_PAYLOAD>>;

    /// Mengisi buffer `out` dengan ID agen berstatus `Enabled` yang punya event siap diproses.
    fn collect_ready_agents(&self, now_utc_ms: u64, out: &mut [AgentId]) -> usize;

    /// Mengubah timer jatuh tempo menjadi event `Wake` secara idempoten.
    fn materialize_due_timers(&mut self, now_utc_ms: u64) -> Result<usize, TarError>;

    /// Menjalankan `CommitTurn` secara atomik dengan pemeriksaan `expected_state_rev`.
    fn commit_turn(&mut self, commit: TurnCommit<MAX_PAYLOAD>) -> Result<(), TarError>;

    /// Mencatat kegagalan turn pada event sumber dan menentukan apakah retry atau `DeadLettered`.
    fn record_event_failure(
        &mut self,
        agent_id: AgentId,
        event_id: EventId,
        max_attempts: u8,
        fault_on_dead_letter: bool,
    ) -> Result<DeliveryState, TarError>;
}
