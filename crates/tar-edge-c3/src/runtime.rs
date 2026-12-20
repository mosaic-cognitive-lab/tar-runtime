//! Runtime edge di atas `tar-core`: state durabel, executor `TRS`, dan antrean sampel.

use tar_core::{
    AgentExecutor, AgentId, AgentRecord, Clock, DeliveryState, EventEnvelope, EventId, EventKind,
    FixedBuf, IdempotencyKey, PersistentStore, TarError, TimerId, TurnArena, TurnBudget, TurnId,
    TurnOutcome,
};

use crate::sleep::validate_wake_at;
use crate::trs::{AlertEvent, ReflexConfig, ReflexEngine, ReflexState};

/// Panjang encoding state agen edge yang dipersistenkan.
pub const EDGE_STATE_LEN: usize = 24;
/// Domain bit untuk `TimerId` turunan edge.
pub const EDGE_TIMER_DOMAIN: u64 = 0x4544_4745_0000_0000;

const EDGE_STATE_VERSION: u8 = 1;

/// State agen edge yang disimpan dalam `AgentRecord::state` (`FixedBuf`).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct EdgeState {
    pub reflex_state: ReflexState,
    pub sample_count: u32,
    pub alert_count: u32,
    pub last_sample_cd: i16,
    pub last_alert: Option<AlertEvent>,
}

impl Default for EdgeState {
    fn default() -> Self {
        Self {
            reflex_state: ReflexState::Normal,
            sample_count: 0,
            alert_count: 0,
            last_sample_cd: 0,
            last_alert: None,
        }
    }
}

impl EdgeState {
    /// Meng-encode state ke 24 byte tetap (little-endian).
    pub fn encode(&self) -> [u8; EDGE_STATE_LEN] {
        let mut out = [0u8; EDGE_STATE_LEN];
        out[0] = EDGE_STATE_VERSION;
        out[1] = match self.reflex_state {
            ReflexState::Normal => 0,
            ReflexState::Alerted => 1,
        };
        out[2..6].copy_from_slice(&self.sample_count.to_le_bytes());
        out[6..10].copy_from_slice(&self.alert_count.to_le_bytes());
        out[10..12].copy_from_slice(&self.last_sample_cd.to_le_bytes());
        if let Some(alert) = self.last_alert {
            out[12..16].copy_from_slice(&alert.sequence.to_le_bytes());
            out[16..18].copy_from_slice(&alert.sample_cd.to_le_bytes());
            out[18..20].copy_from_slice(&alert.threshold_cd.to_le_bytes());
            out[20..22].copy_from_slice(&alert.hysteresis_cd.to_le_bytes());
        }
        out
    }

    /// Men-decode state; buffer kosong berarti agen baru (`Default`).
    pub fn decode(bytes: &[u8]) -> Result<Self, TarError> {
        if bytes.is_empty() {
            return Ok(Self::default());
        }
        if bytes.len() != EDGE_STATE_LEN || bytes[0] != EDGE_STATE_VERSION {
            return Err(TarError::SerializationFailure);
        }
        let reflex_state = match bytes[1] {
            0 => ReflexState::Normal,
            1 => ReflexState::Alerted,
            _ => return Err(TarError::SerializationFailure),
        };
        if bytes[22] != 0 || bytes[23] != 0 {
            return Err(TarError::SerializationFailure);
        }
        let sample_count = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        let alert_count = u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]);
        let last_sample_cd = i16::from_le_bytes([bytes[10], bytes[11]]);
        let sequence = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let last_alert = if sequence == 0 {
            None
        } else {
            Some(AlertEvent {
                sequence,
                sample_cd: i16::from_le_bytes([bytes[16], bytes[17]]),
                threshold_cd: i16::from_le_bytes([bytes[18], bytes[19]]),
                hysteresis_cd: i16::from_le_bytes([bytes[20], bytes[21]]),
            })
        };
        Ok(Self {
            reflex_state,
            sample_count,
            alert_count,
            last_sample_cd,
            last_alert,
        })
    }

    /// Memuat state dari `FixedBuf` milik `AgentRecord`.
    pub fn from_agent_state<const N: usize>(buf: &FixedBuf<N>) -> Result<Self, TarError> {
        Self::decode(buf.as_slice())
    }

    /// Menyalin state ke `FixedBuf` untuk `TurnCommit`.
    pub fn to_fixed<const N: usize>(&self) -> Result<FixedBuf<N>, TarError> {
        FixedBuf::from_slice(&self.encode())
    }
}

/// Executor turn edge: membaca sampel `Input` (2 byte i16 LE), menjalankan TRS, dan
/// mengembalikan `SleepUntil` bila alert dipancarkan dan `sleep_after_alert_ms > 0`.
#[derive(Copy, Clone, Debug)]
pub struct EdgeExecutor {
    pub reflex: ReflexConfig,
    pub sleep_after_alert_ms: u64,
}

impl EdgeExecutor {
    pub fn new(reflex: ReflexConfig, sleep_after_alert_ms: u64) -> Result<Self, TarError> {
        Ok(Self {
            reflex: reflex.validate()?,
            sleep_after_alert_ms,
        })
    }
}

impl<const MAX_PAYLOAD: usize> AgentExecutor<MAX_PAYLOAD> for EdgeExecutor {
    fn execute_turn(
        &mut self,
        agent: &AgentRecord<MAX_PAYLOAD>,
        event: &EventEnvelope<MAX_PAYLOAD>,
        _turn_id: TurnId,
        _budget: TurnBudget,
        _arena: &mut TurnArena<'_>,
        clock: &dyn Clock,
    ) -> TurnOutcome<MAX_PAYLOAD> {
        let mut state = match EdgeState::from_agent_state(&agent.state) {
            Ok(state) => state,
            Err(error) => {
                return TurnOutcome::Failed {
                    error,
                    retryable: false,
                }
            }
        };

        let alert = match event.kind {
            EventKind::Wake => None,
            EventKind::Input => {
                let payload = event.payload.as_slice();
                if payload.len() != 2 {
                    return TurnOutcome::Failed {
                        error: TarError::InvalidInput,
                        retryable: false,
                    };
                }
                let sample_cd = i16::from_le_bytes([payload[0], payload[1]]);
                let mut engine = match ReflexEngine::restore(
                    self.reflex,
                    state.reflex_state,
                    u64::from(state.sample_count),
                    state.alert_count,
                ) {
                    Ok(engine) => engine,
                    Err(error) => {
                        return TurnOutcome::Failed {
                            error,
                            retryable: false,
                        }
                    }
                };
                let decision = engine.observe(sample_cd);
                state.reflex_state = engine.state();
                state.sample_count = state.sample_count.saturating_add(1);
                state.alert_count = engine.alert_count();
                state.last_sample_cd = sample_cd;
                if let Some(alert) = decision.alert {
                    state.last_alert = Some(alert);
                }
                decision.alert
            }
            _ => None,
        };

        let next_state = match state.to_fixed::<MAX_PAYLOAD>() {
            Ok(next_state) => next_state,
            Err(error) => {
                return TurnOutcome::Failed {
                    error,
                    retryable: false,
                }
            }
        };

        if alert.is_some() && self.sleep_after_alert_ms > 0 {
            let now = clock.now_utc_ms();
            let Some(wake_at) = now.checked_add(self.sleep_after_alert_ms) else {
                return TurnOutcome::Failed {
                    error: TarError::InvalidInput,
                    retryable: false,
                };
            };
            if validate_wake_at(wake_at, now).is_err() {
                return TurnOutcome::Failed {
                    error: TarError::InvalidInput,
                    retryable: false,
                };
            }
            let timer_id = TimerId(EDGE_TIMER_DOMAIN | u64::from(state.alert_count));
            TurnOutcome::SleepUntil {
                next_state,
                timer_id,
                wake_at_utc_ms: wake_at,
            }
        } else {
            TurnOutcome::Completed { next_state }
        }
    }
}

/// Meng-enqueue satu sampel `i16` LE sebagai event `Input` (idempoten lewat `idempotency_key`).
#[allow(clippy::too_many_arguments)]
pub fn enqueue_sample<const MAX_PAYLOAD: usize, S: PersistentStore<MAX_PAYLOAD>>(
    store: &mut S,
    agent_id: AgentId,
    event_id: EventId,
    enqueue_seq: u64,
    sample_cd: i16,
    now_utc_ms: u64,
    idempotency_key: IdempotencyKey,
) -> Result<EventId, TarError> {
    let payload = FixedBuf::<MAX_PAYLOAD>::from_slice(&sample_cd.to_le_bytes())?;
    store.enqueue_event(EventEnvelope {
        event_id,
        agent_id,
        kind: EventKind::Input,
        schema_version: 1,
        enqueue_seq,
        created_utc_ms: now_utc_ms,
        not_before_utc_ms: None,
        idempotency_key,
        payload,
        attempt_count: 0,
        state: DeliveryState::Pending,
    })
}
