//! Encoder/decoder biner sederhana untuk record `TAR-0` di dalam frame `TWAL`.

use tar_core::{
    AgentId, AgentRecord, CapabilityId, DeliveryState, EventEnvelope, EventId, EventKind,
    FixedBuf, IdempotencyKey, Lifecycle, Revision, TarError, TimerId, TimerRecord, TurnCommit,
    TurnId, MAX_AGENT_CAPS,
};

pub const REC_UPSERT_AGENT: u8 = 1;
pub const REC_ENQUEUE_EVENT: u8 = 2;
pub const REC_COMMIT_TURN: u8 = 3;
pub const REC_EVENT_FAILURE: u8 = 4;
pub const REC_UPSERT_TIMER: u8 = 5;

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_u8(&mut self) -> Result<u8, TarError> {
        let v = *self.buf.get(self.pos).ok_or(TarError::SerializationFailure)?;
        self.pos += 1;
        Ok(v)
    }

    fn read_bool(&mut self) -> Result<bool, TarError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(TarError::SerializationFailure),
        }
    }

    fn read_u16(&mut self) -> Result<u16, TarError> {
        let end = self.pos.checked_add(2).ok_or(TarError::SerializationFailure)?;
        let slice = self.buf.get(self.pos..end).ok_or(TarError::SerializationFailure)?;
        self.pos = end;
        Ok(u16::from_le_bytes([slice[0], slice[1]]))
    }

    fn read_u64(&mut self) -> Result<u64, TarError> {
        let end = self.pos.checked_add(8).ok_or(TarError::SerializationFailure)?;
        let slice = self.buf.get(self.pos..end).ok_or(TarError::SerializationFailure)?;
        self.pos = end;
        let mut b = [0u8; 8];
        b.copy_from_slice(slice);
        Ok(u64::from_le_bytes(b))
    }

    fn read_fixed<const N: usize>(&mut self) -> Result<FixedBuf<N>, TarError> {
        let len = self.read_u16()? as usize;
        let end = self.pos.checked_add(len).ok_or(TarError::SerializationFailure)?;
        let slice = self.buf.get(self.pos..end).ok_or(TarError::SerializationFailure)?;
        self.pos = end;
        FixedBuf::from_slice(slice)
    }

    fn read_opt_u64(&mut self) -> Result<Option<u64>, TarError> {
        if self.read_bool()? {
            Ok(Some(self.read_u64()?))
        } else {
            Ok(None)
        }
    }
}

fn push_u8(out: &mut Vec<u8>, v: u8) {
    out.push(v);
}

fn push_bool(out: &mut Vec<u8>, v: bool) {
    out.push(if v { 1 } else { 0 });
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_opt_u64(out: &mut Vec<u8>, v: Option<u64>) {
    match v {
        Some(x) => {
            push_bool(out, true);
            push_u64(out, x);
        }
        None => push_bool(out, false),
    }
}

fn push_bytes(out: &mut Vec<u8>, src: &[u8]) -> Result<(), TarError> {
    let len = u16::try_from(src.len()).map_err(|_| TarError::SerializationFailure)?;
    push_u16(out, len);
    out.extend_from_slice(src);
    Ok(())
}

fn lifecycle_to_u8(lc: Lifecycle) -> u8 {
    match lc {
        Lifecycle::Enabled => 1,
        Lifecycle::Disabled => 2,
        Lifecycle::Sleeping => 3,
        Lifecycle::WaitingForEvent => 4,
        Lifecycle::Faulted => 5,
        Lifecycle::Archived => 6,
    }
}

fn lifecycle_from_u8(v: u8) -> Result<Lifecycle, TarError> {
    match v {
        1 => Ok(Lifecycle::Enabled),
        2 => Ok(Lifecycle::Disabled),
        3 => Ok(Lifecycle::Sleeping),
        4 => Ok(Lifecycle::WaitingForEvent),
        5 => Ok(Lifecycle::Faulted),
        6 => Ok(Lifecycle::Archived),
        _ => Err(TarError::SerializationFailure),
    }
}

fn kind_to_u8(k: EventKind) -> u8 {
    match k {
        EventKind::Input => 1,
        EventKind::Wake => 2,
        EventKind::Continuation => 3,
        EventKind::ToolCompleted => 4,
        EventKind::Operator => 5,
    }
}

fn kind_from_u8(v: u8) -> Result<EventKind, TarError> {
    match v {
        1 => Ok(EventKind::Input),
        2 => Ok(EventKind::Wake),
        3 => Ok(EventKind::Continuation),
        4 => Ok(EventKind::ToolCompleted),
        5 => Ok(EventKind::Operator),
        _ => Err(TarError::SerializationFailure),
    }
}

fn delivery_to_u8(s: DeliveryState) -> u8 {
    match s {
        DeliveryState::Pending => 1,
        DeliveryState::Claimed => 2,
        DeliveryState::Completed => 3,
        DeliveryState::DeadLettered => 4,
    }
}

fn delivery_from_u8(v: u8) -> Result<DeliveryState, TarError> {
    match v {
        1 => Ok(DeliveryState::Pending),
        2 => Ok(DeliveryState::Claimed),
        3 => Ok(DeliveryState::Completed),
        4 => Ok(DeliveryState::DeadLettered),
        _ => Err(TarError::SerializationFailure),
    }
}

pub fn encode_agent<const N: usize>(r: &AgentRecord<N>, out: &mut Vec<u8>) -> Result<(), TarError> {
    out.clear();
    push_u64(out, r.agent_id.0);
    push_u64(out, r.definition_rev.0);
    push_u64(out, r.state_rev.0);
    push_u16(out, r.state_schema_version);
    push_u8(out, lifecycle_to_u8(r.lifecycle));
    push_opt_u64(out, r.wake_timer_id.map(|t| t.0));
    push_opt_u64(out, r.wake_at_utc_ms);
    for cap in &r.allowed_caps {
        match cap {
            Some(c) => {
                push_bool(out, true);
                push_u16(out, c.0);
            }
            None => push_bool(out, false),
        }
    }
    push_bytes(out, r.state.as_slice())
}

pub fn decode_agent<const N: usize>(buf: &[u8]) -> Result<AgentRecord<N>, TarError> {
    let mut rd = Reader::new(buf);
    let agent_id = AgentId(rd.read_u64()?);
    let definition_rev = Revision(rd.read_u64()?);
    let state_rev = Revision(rd.read_u64()?);
    let state_schema_version = rd.read_u16()?;
    let lifecycle = lifecycle_from_u8(rd.read_u8()?)?;
    let wake_timer_id = rd.read_opt_u64()?.map(TimerId);
    let wake_at_utc_ms = rd.read_opt_u64()?;
    let mut allowed_caps = [None; MAX_AGENT_CAPS];
    for slot in &mut allowed_caps {
        if rd.read_bool()? {
            *slot = Some(CapabilityId(rd.read_u16()?));
        }
    }
    let state = rd.read_fixed::<N>()?;
    Ok(AgentRecord {
        agent_id,
        definition_rev,
        state_rev,
        state_schema_version,
        lifecycle,
        wake_timer_id,
        wake_at_utc_ms,
        allowed_caps,
        state,
    })
}

fn write_event<const N: usize>(e: &EventEnvelope<N>, out: &mut Vec<u8>) -> Result<(), TarError> {
    push_u64(out, e.event_id.0);
    push_u64(out, e.agent_id.0);
    push_u8(out, kind_to_u8(e.kind));
    push_u16(out, e.schema_version);
    push_u64(out, e.enqueue_seq);
    push_u64(out, e.created_utc_ms);
    push_opt_u64(out, e.not_before_utc_ms);
    push_u64(out, e.idempotency_key.0);
    push_u8(out, e.attempt_count);
    push_u8(out, delivery_to_u8(e.state));
    push_bytes(out, e.payload.as_slice())
}

fn read_event<const N: usize>(rd: &mut Reader<'_>) -> Result<EventEnvelope<N>, TarError> {
    let event_id = EventId(rd.read_u64()?);
    let agent_id = AgentId(rd.read_u64()?);
    let kind = kind_from_u8(rd.read_u8()?)?;
    let schema_version = rd.read_u16()?;
    let enqueue_seq = rd.read_u64()?;
    let created_utc_ms = rd.read_u64()?;
    let not_before_utc_ms = rd.read_opt_u64()?;
    let idempotency_key = IdempotencyKey(rd.read_u64()?);
    let attempt_count = rd.read_u8()?;
    let state = delivery_from_u8(rd.read_u8()?)?;
    let payload = rd.read_fixed::<N>()?;
    Ok(EventEnvelope {
        event_id,
        agent_id,
        kind,
        schema_version,
        enqueue_seq,
        created_utc_ms,
        not_before_utc_ms,
        idempotency_key,
        payload,
        attempt_count,
        state,
    })
}

pub fn encode_event<const N: usize>(e: &EventEnvelope<N>, out: &mut Vec<u8>) -> Result<(), TarError> {
    out.clear();
    write_event(e, out)
}

pub fn decode_event<const N: usize>(buf: &[u8]) -> Result<EventEnvelope<N>, TarError> {
    let mut rd = Reader::new(buf);
    read_event(&mut rd)
}

fn write_timer(t: &TimerRecord, out: &mut Vec<u8>) {
    push_u64(out, t.timer_id.0);
    push_u64(out, t.agent_id.0);
    push_u64(out, t.wake_at_utc_ms);
    push_u64(out, t.agent_state_rev.0);
    push_u64(out, t.idempotency_key.0);
    push_bool(out, t.active);
    push_bool(out, t.delivered);
}

fn read_timer(rd: &mut Reader<'_>) -> Result<TimerRecord, TarError> {
    Ok(TimerRecord {
        timer_id: TimerId(rd.read_u64()?),
        agent_id: AgentId(rd.read_u64()?),
        wake_at_utc_ms: rd.read_u64()?,
        agent_state_rev: Revision(rd.read_u64()?),
        idempotency_key: IdempotencyKey(rd.read_u64()?),
        active: rd.read_bool()?,
        delivered: rd.read_bool()?,
    })
}

pub fn encode_timer(t: &TimerRecord, out: &mut Vec<u8>) {
    out.clear();
    write_timer(t, out);
}

pub fn decode_timer(buf: &[u8]) -> Result<TimerRecord, TarError> {
    let mut rd = Reader::new(buf);
    read_timer(&mut rd)
}

pub fn encode_commit<const N: usize>(c: &TurnCommit<N>, out: &mut Vec<u8>) -> Result<(), TarError> {
    out.clear();
    push_u64(out, c.agent_id.0);
    push_u64(out, c.turn_id.0);
    push_u64(out, c.definition_rev.0);
    push_u64(out, c.expected_state_rev.0);
    push_u64(out, c.new_state_rev.0);
    push_u64(out, c.source_event_id.0);
    push_u8(out, lifecycle_to_u8(c.next_lifecycle));
    push_bytes(out, c.next_state.as_slice())?;
    match &c.continuation_event {
        Some(ev) => {
            push_bool(out, true);
            write_event(ev, out)?;
        }
        None => push_bool(out, false),
    }
    match &c.schedule_timer {
        Some(t) => {
            push_bool(out, true);
            write_timer(t, out);
        }
        None => push_bool(out, false),
    }
    Ok(())
}

pub fn decode_commit<const N: usize>(buf: &[u8]) -> Result<TurnCommit<N>, TarError> {
    let mut rd = Reader::new(buf);
    let agent_id = AgentId(rd.read_u64()?);
    let turn_id = TurnId(rd.read_u64()?);
    let definition_rev = Revision(rd.read_u64()?);
    let expected_state_rev = Revision(rd.read_u64()?);
    let new_state_rev = Revision(rd.read_u64()?);
    let source_event_id = EventId(rd.read_u64()?);
    let next_lifecycle = lifecycle_from_u8(rd.read_u8()?)?;
    let next_state = rd.read_fixed::<N>()?;
    let continuation_event = if rd.read_bool()? {
        Some(read_event::<N>(&mut rd)?)
    } else {
        None
    };
    let schedule_timer = if rd.read_bool()? {
        Some(read_timer(&mut rd)?)
    } else {
        None
    };
    Ok(TurnCommit {
        agent_id,
        turn_id,
        definition_rev,
        expected_state_rev,
        new_state_rev,
        source_event_id,
        next_lifecycle,
        next_state,
        continuation_event,
        schedule_timer,
    })
}

pub fn encode_failure(
    agent_id: AgentId,
    event_id: EventId,
    max_attempts: u8,
    fault_on_dead_letter: bool,
    out: &mut Vec<u8>,
) {
    out.clear();
    push_u64(out, agent_id.0);
    push_u64(out, event_id.0);
    push_u8(out, max_attempts);
    push_bool(out, fault_on_dead_letter);
}

pub fn decode_failure(buf: &[u8]) -> Result<(AgentId, EventId, u8, bool), TarError> {
    let mut rd = Reader::new(buf);
    Ok((
        AgentId(rd.read_u64()?),
        EventId(rd.read_u64()?),
        rd.read_u8()?,
        rd.read_bool()?,
    ))
}
