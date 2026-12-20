//! Append-only Binary WAL + CRC32 (`tar-store-host`, ADR-015).
//!
//! Zero external dependency: cepat, deterministik, mendukung pemulihan *tail-truncation*
//! saat terjadi crash di tengah penulisan dan kompaksi snapshot atomik.

#![forbid(unsafe_code)]

pub mod codec;

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use tar_core::{
    AgentId, AgentRecord, DeliveryState, EventEnvelope, EventId, EventKind, FixedBuf,
    IdempotencyKey, Lifecycle, PersistentStore, TarError, TimerId, TimerRecord, TurnCommit,
};
use tar_wire::{decode_wal_frame, encode_wal_frame, WAL_HEADER_LEN, WAL_TRAILER_LEN};

/// Statistik pemulihan dan ukuran log WAL saat ini.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct WalStats {
    pub replayed_frames: usize,
    pub recovered_torn_bytes: usize,
    pub wal_bytes: u64,
}

/// Implementasi `PersistentStore` berbasis Write-Ahead Log biner + CRC32.
pub struct WalStore<const MAX_PAYLOAD: usize> {
    path: PathBuf,
    file: Option<File>,
    sync_on_write: bool,
    agents: BTreeMap<AgentId, AgentRecord<MAX_PAYLOAD>>,
    events: BTreeMap<EventId, EventEnvelope<MAX_PAYLOAD>>,
    idempotency: BTreeMap<IdempotencyKey, EventId>,
    timers: BTreeMap<TimerId, TimerRecord>,
    next_wake_event_id: u64,
    next_wake_seq: u64,
    payload_buf: Vec<u8>,
    frame_buf: Vec<u8>,
    stats: WalStats,
}

impl<const MAX_PAYLOAD: usize> WalStore<MAX_PAYLOAD> {
    /// Membuka (atau membuat) file WAL dan merekonstruksi seluruh state durabel.
    /// Jika ditemukan tail frame rusak/terpotong akibat crash, file dipotong aman ke offset valid terakhir.
    pub fn open(path: impl AsRef<Path>, sync_on_write: bool) -> Result<Self, TarError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|_| TarError::PersistenceFailure)?;
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|_| TarError::PersistenceFailure)?;

        let mut raw = Vec::new();
        file.seek(SeekFrom::Start(0))
            .map_err(|_| TarError::PersistenceFailure)?;
        file.read_to_end(&mut raw)
            .map_err(|_| TarError::PersistenceFailure)?;

        let mut store = Self {
            path,
            file: Some(file),
            sync_on_write,
            agents: BTreeMap::new(),
            events: BTreeMap::new(),
            idempotency: BTreeMap::new(),
            timers: BTreeMap::new(),
            next_wake_event_id: 9_000_000,
            next_wake_seq: 9_000_000,
            payload_buf: Vec::with_capacity(512),
            frame_buf: Vec::with_capacity(512),
            stats: WalStats {
                replayed_frames: 0,
                recovered_torn_bytes: 0,
                wal_bytes: 0,
            },
        };

        let mut offset = 0usize;
        while offset < raw.len() {
            match decode_wal_frame(&raw[offset..]) {
                Ok((frame, consumed)) => {
                    if store.apply_replayed_frame(frame.rec_type, frame.payload).is_err() {
                        break;
                    }
                    offset += consumed;
                    store.stats.replayed_frames += 1;
                }
                Err(_) => break,
            }
        }

        if offset < raw.len() {
            store.stats.recovered_torn_bytes = raw.len() - offset;
            let f = store.file.as_mut().ok_or(TarError::PersistenceFailure)?;
            f.set_len(offset as u64)
                .map_err(|_| TarError::PersistenceFailure)?;
            f.sync_all().map_err(|_| TarError::PersistenceFailure)?;
        }
        store
            .file
            .as_mut()
            .ok_or(TarError::PersistenceFailure)?
            .seek(SeekFrom::End(0))
            .map_err(|_| TarError::PersistenceFailure)?;
        store.stats.wal_bytes = offset as u64;

        Ok(store)
    }

    /// Statistik hasil replay/pemulihan WAL.
    pub fn stats(&self) -> WalStats {
        self.stats
    }

    /// Mendaftarkan atau memperbarui agen secara durabel.
    pub fn upsert_agent(&mut self, record: AgentRecord<MAX_PAYLOAD>) -> Result<(), TarError> {
        codec::encode_agent(&record, &mut self.payload_buf)?;
        self.append_frame(codec::REC_UPSERT_AGENT)?;
        self.agents.insert(record.agent_id, record);
        Ok(())
    }

    /// Mengambil event berdasarkan ID (inspeksi/pengujian).
    pub fn get_event(&self, event_id: EventId) -> Option<&EventEnvelope<MAX_PAYLOAD>> {
        self.events.get(&event_id)
    }

    /// Kompaksi WAL ke snapshot baru secara atomik: hanya menyimpan agen aktif,
    /// event belum selesai, dan timer aktif.
    pub fn compact(&mut self) -> Result<WalStats, TarError> {
        let tmp_path = self.path.with_extension("compact.tmp");
        let mut tmp_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|_| TarError::PersistenceFailure)?;

        let mut payload = Vec::with_capacity(512);
        let mut frame = Vec::with_capacity(512);
        let mut bytes_written = 0u64;
        let mut frames_written = 0usize;

        for agent in self.agents.values() {
            codec::encode_agent(agent, &mut payload)?;
            bytes_written += write_frame_to(&mut tmp_file, codec::REC_UPSERT_AGENT, &payload, &mut frame)?;
            frames_written += 1;
        }
        for ev in self.events.values() {
            if matches!(ev.state, DeliveryState::Pending | DeliveryState::Claimed) {
                codec::encode_event(ev, &mut payload)?;
                bytes_written += write_frame_to(&mut tmp_file, codec::REC_ENQUEUE_EVENT, &payload, &mut frame)?;
                frames_written += 1;
            }
        }
        for timer in self.timers.values() {
            if timer.active && !timer.delivered {
                codec::encode_timer(timer, &mut payload);
                bytes_written += write_frame_to(&mut tmp_file, codec::REC_UPSERT_TIMER, &payload, &mut frame)?;
                frames_written += 1;
            }
        }

        tmp_file.sync_all().map_err(|_| TarError::PersistenceFailure)?;
        drop(tmp_file);

        // Tutup semua handle sebelum rename agar aman di Windows.
        drop(self.file.take());

        fs::rename(&tmp_path, &self.path).map_err(|_| TarError::PersistenceFailure)?;
        let mut reopened = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)
            .map_err(|_| TarError::PersistenceFailure)?;
        reopened
            .seek(SeekFrom::End(0))
            .map_err(|_| TarError::PersistenceFailure)?;
        self.file = Some(reopened);

        // Bersihkan event selesai dari indeks RAM juga.
        let finished_ids: Vec<EventId> = self
            .events
            .iter()
            .filter(|(_, e)| matches!(e.state, DeliveryState::Completed | DeliveryState::DeadLettered))
            .map(|(id, _)| *id)
            .collect();
        for id in finished_ids {
            if let Some(ev) = self.events.remove(&id) {
                self.idempotency.remove(&ev.idempotency_key);
            }
        }

        self.stats = WalStats {
            replayed_frames: frames_written,
            recovered_torn_bytes: 0,
            wal_bytes: bytes_written,
        };
        Ok(self.stats)
    }

    fn append_frame(&mut self, rec_type: u8) -> Result<(), TarError> {
        let f = self.file.as_mut().ok_or(TarError::PersistenceFailure)?;
        let written = write_frame_to(f, rec_type, &self.payload_buf, &mut self.frame_buf)?;
        if self.sync_on_write {
            f.sync_data().map_err(|_| TarError::PersistenceFailure)?;
        }
        self.stats.wal_bytes = self.stats.wal_bytes.saturating_add(written);
        Ok(())
    }

    fn apply_replayed_frame(&mut self, rec_type: u8, payload: &[u8]) -> Result<(), TarError> {
        match rec_type {
            codec::REC_UPSERT_AGENT => {
                let agent = codec::decode_agent::<MAX_PAYLOAD>(payload)?;
                self.agents.insert(agent.agent_id, agent);
                Ok(())
            }
            codec::REC_ENQUEUE_EVENT => {
                let ev = codec::decode_event::<MAX_PAYLOAD>(payload)?;
                self.apply_enqueue_in_mem(ev)?;
                Ok(())
            }
            codec::REC_COMMIT_TURN => {
                let commit = codec::decode_commit::<MAX_PAYLOAD>(payload)?;
                self.apply_commit_in_mem(commit)
            }
            codec::REC_EVENT_FAILURE => {
                let (agent_id, event_id, max_attempts, fault) = codec::decode_failure(payload)?;
                let _ = self.apply_failure_in_mem(agent_id, event_id, max_attempts, fault)?;
                Ok(())
            }
            codec::REC_UPSERT_TIMER => {
                let timer = codec::decode_timer(payload)?;
                self.timers.insert(timer.timer_id, timer);
                Ok(())
            }
            _ => Err(TarError::UnsupportedSchema),
        }
    }

    fn apply_enqueue_in_mem(&mut self, event: EventEnvelope<MAX_PAYLOAD>) -> Result<EventId, TarError> {
        if let Some(&existing) = self.idempotency.get(&event.idempotency_key) {
            return Ok(existing);
        }
        let lc = self.agents.get(&event.agent_id).ok_or(TarError::NotFound)?.lifecycle;
        if lc == Lifecycle::Archived {
            return Err(TarError::PermissionDenied);
        }
        let id = event.event_id;
        let key = event.idempotency_key;
        let agent_id = event.agent_id;
        let kind = event.kind;
        self.next_wake_event_id = self.next_wake_event_id.max(id.0.saturating_add(1));
        self.next_wake_seq = self.next_wake_seq.max(event.enqueue_seq.saturating_add(1));
        self.events.insert(id, event);
        self.idempotency.insert(key, id);

        if let Some(agent) = self.agents.get_mut(&agent_id) {
            if agent.lifecycle == Lifecycle::WaitingForEvent
                || (agent.lifecycle == Lifecycle::Sleeping && kind == EventKind::Wake)
            {
                agent.lifecycle = Lifecycle::Enabled;
                agent.wake_timer_id = None;
                agent.wake_at_utc_ms = None;
            }
        }
        Ok(id)
    }

    fn apply_commit_in_mem(&mut self, commit: TurnCommit<MAX_PAYLOAD>) -> Result<(), TarError> {
        let current_rev = self
            .agents
            .get(&commit.agent_id)
            .ok_or(TarError::NotFound)?
            .state_rev;
        if current_rev != commit.expected_state_rev {
            return Err(TarError::StaleRevision);
        }
        let src = self
            .events
            .get_mut(&commit.source_event_id)
            .ok_or(TarError::NotFound)?;
        src.state = DeliveryState::Completed;

        let agent = self
            .agents
            .get_mut(&commit.agent_id)
            .ok_or(TarError::NotFound)?;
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

        if let Some(cont) = commit.continuation_event {
            let cid = cont.event_id;
            let ckey = cont.idempotency_key;
            self.events.insert(cid, cont);
            self.idempotency.insert(ckey, cid);
        }
        if let Some(timer) = commit.schedule_timer {
            self.timers.insert(timer.timer_id, timer);
        }
        Ok(())
    }

    fn apply_failure_in_mem(
        &mut self,
        agent_id: AgentId,
        event_id: EventId,
        max_attempts: u8,
        fault_on_dead_letter: bool,
    ) -> Result<DeliveryState, TarError> {
        let ev = self.events.get_mut(&event_id).ok_or(TarError::NotFound)?;
        ev.attempt_count = ev.attempt_count.saturating_add(1);
        let mut next = DeliveryState::Pending;
        if ev.attempt_count >= max_attempts {
            ev.state = DeliveryState::DeadLettered;
            next = DeliveryState::DeadLettered;
        }
        if next == DeliveryState::DeadLettered && fault_on_dead_letter {
            if let Some(agent) = self.agents.get_mut(&agent_id) {
                agent.lifecycle = Lifecycle::Faulted;
            }
        }
        Ok(next)
    }
}

fn write_frame_to(
    file: &mut File,
    rec_type: u8,
    payload: &[u8],
    frame_buf: &mut Vec<u8>,
) -> Result<u64, TarError> {
    let needed = WAL_HEADER_LEN + payload.len() + WAL_TRAILER_LEN;
    if frame_buf.len() < needed {
        frame_buf.resize(needed, 0);
    }
    let n = encode_wal_frame(rec_type, payload, frame_buf).map_err(|_| TarError::SerializationFailure)?;
    file.write_all(&frame_buf[..n])
        .map_err(|_| TarError::PersistenceFailure)?;
    Ok(n as u64)
}

impl<const MAX_PAYLOAD: usize> PersistentStore<MAX_PAYLOAD> for WalStore<MAX_PAYLOAD> {
    fn load_agent(&self, agent_id: AgentId) -> Result<AgentRecord<MAX_PAYLOAD>, TarError> {
        self.agents.get(&agent_id).copied().ok_or(TarError::NotFound)
    }

    fn enqueue_event(&mut self, event: EventEnvelope<MAX_PAYLOAD>) -> Result<EventId, TarError> {
        if let Some(&existing) = self.idempotency.get(&event.idempotency_key) {
            return Ok(existing);
        }
        let lc = self.load_agent(event.agent_id)?.lifecycle;
        if lc == Lifecycle::Archived {
            return Err(TarError::PermissionDenied);
        }
        codec::encode_event(&event, &mut self.payload_buf)?;
        self.append_frame(codec::REC_ENQUEUE_EVENT)?;
        self.apply_enqueue_in_mem(event)
    }

    fn next_pending_event(
        &self,
        agent_id: AgentId,
        now_utc_ms: u64,
    ) -> Option<EventEnvelope<MAX_PAYLOAD>> {
        self.events
            .values()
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
        for agent in self.agents.values() {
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
        let due: Vec<TimerRecord> = self
            .timers
            .values()
            .copied()
            .filter(|t| t.active && !t.delivered && t.wake_at_utc_ms <= now_utc_ms)
            .collect();

        let mut count = 0;
        for mut timer in due {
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
            self.enqueue_event(wake_event)?;
            timer.active = false;
            timer.delivered = true;
            codec::encode_timer(&timer, &mut self.payload_buf);
            self.append_frame(codec::REC_UPSERT_TIMER)?;
            self.timers.insert(timer.timer_id, timer);
            count += 1;
        }
        Ok(count)
    }

    fn commit_turn(&mut self, commit: TurnCommit<MAX_PAYLOAD>) -> Result<(), TarError> {
        // Validasi dulu di memori sebelum menulis ke WAL.
        let current_rev = self.load_agent(commit.agent_id)?.state_rev;
        if current_rev != commit.expected_state_rev {
            return Err(TarError::StaleRevision);
        }
        if !self.events.contains_key(&commit.source_event_id) {
            return Err(TarError::NotFound);
        }
        codec::encode_commit(&commit, &mut self.payload_buf)?;
        self.append_frame(codec::REC_COMMIT_TURN)?;
        self.apply_commit_in_mem(commit)
    }

    fn record_event_failure(
        &mut self,
        agent_id: AgentId,
        event_id: EventId,
        max_attempts: u8,
        fault_on_dead_letter: bool,
    ) -> Result<DeliveryState, TarError> {
        if !self.events.contains_key(&event_id) {
            return Err(TarError::NotFound);
        }
        codec::encode_failure(
            agent_id,
            event_id,
            max_attempts,
            fault_on_dead_letter,
            &mut self.payload_buf,
        );
        self.append_frame(codec::REC_EVENT_FAILURE)?;
        self.apply_failure_in_mem(agent_id, event_id, max_attempts, fault_on_dead_letter)
    }
}
