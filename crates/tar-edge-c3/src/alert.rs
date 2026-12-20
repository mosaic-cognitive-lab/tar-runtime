//! Payload alert `TRS` dan frame `TCMP` tervalidasi CRC32.

use tar_wire::{
    decode_tcmp, encode_tcmp, TcmpEnvelope, TcmpKind, TCMP_HEADER_LEN, TCMP_TRAILER_LEN,
    TCMP_VERSION,
};

use crate::trs::AlertEvent;
use crate::EdgeError;

/// `payload_type` resmi alert TRS (0x0101 = modul 01 TRS, pesan 01 alert).
pub const ALERT_PAYLOAD_TYPE: u16 = 0x0101;
/// Versi payload alert.
pub const ALERT_PAYLOAD_VERSION: u8 = 1;
/// Ukuran payload alert tetap: versi(1) + reserved(1) + sample(2) + threshold(2) +
/// hysteresis(2) + sequence(4).
pub const ALERT_PAYLOAD_LEN: usize = 12;
/// Ukuran maksimum frame TCMP alert (header 72 + payload 12 + CRC 4).
pub const ALERT_FRAME_MAX_LEN: usize = TCMP_HEADER_LEN + ALERT_PAYLOAD_LEN + TCMP_TRAILER_LEN;

/// Metadata amplop TCMP untuk alert yang dipancarkan node edge.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct AlertMeta {
    pub priority: u8,
    pub message_id: u64,
    pub correlation_id: u64,
    pub timestamp_ms: u64,
    pub from_agent: u64,
    pub from_module: u16,
    pub from_node: u16,
    pub to_agent: u64,
    pub to_module: u16,
    pub to_node: u16,
    pub goal_id: u64,
    pub deadline_ms: u32,
}

impl AlertMeta {
    /// Metadata default untuk node edge: dari `TRS` (module 1) ke gateway (agent 1, module 0).
    pub const fn edge_default(message_id: u64, timestamp_ms: u64) -> Self {
        Self {
            priority: 2,
            message_id,
            correlation_id: 0,
            timestamp_ms,
            from_agent: 1,
            from_module: 1,
            from_node: 1,
            to_agent: 1,
            to_module: 0,
            to_node: 0,
            goal_id: 0,
            deadline_ms: 5_000,
        }
    }
}

/// Alert yang sudah didecode beserta amplop TCMP zero-copy.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct DecodedAlert<'a> {
    pub envelope: TcmpEnvelope<'a>,
    pub alert: AlertEvent,
}

/// Meng-encode payload alert 12 byte little-endian.
pub fn encode_alert_payload(alert: &AlertEvent, out: &mut [u8; ALERT_PAYLOAD_LEN]) {
    out.fill(0);
    out[0] = ALERT_PAYLOAD_VERSION;
    out[2..4].copy_from_slice(&alert.sample_cd.to_le_bytes());
    out[4..6].copy_from_slice(&alert.threshold_cd.to_le_bytes());
    out[6..8].copy_from_slice(&alert.hysteresis_cd.to_le_bytes());
    out[8..12].copy_from_slice(&alert.sequence.to_le_bytes());
}

/// Men-decode payload alert; ukuran/versi/reserved yang salah ditolak eksplisit.
pub fn decode_alert_payload(payload: &[u8]) -> Result<AlertEvent, EdgeError> {
    if payload.len() != ALERT_PAYLOAD_LEN || payload[0] != ALERT_PAYLOAD_VERSION || payload[1] != 0
    {
        return Err(EdgeError::MalformedPayload);
    }
    Ok(AlertEvent {
        sample_cd: i16::from_le_bytes([payload[2], payload[3]]),
        threshold_cd: i16::from_le_bytes([payload[4], payload[5]]),
        hysteresis_cd: i16::from_le_bytes([payload[6], payload[7]]),
        sequence: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
    })
}

/// Meng-encode alert menjadi frame TCMP `Event` lengkap (header + payload + CRC32).
pub fn encode_alert_tcmp(
    alert: &AlertEvent,
    meta: &AlertMeta,
    out: &mut [u8],
) -> Result<usize, EdgeError> {
    let mut payload = [0u8; ALERT_PAYLOAD_LEN];
    encode_alert_payload(alert, &mut payload);
    let env = TcmpEnvelope {
        version: TCMP_VERSION,
        kind: TcmpKind::Event,
        priority: meta.priority,
        message_id: meta.message_id,
        correlation_id: meta.correlation_id,
        timestamp_ms: meta.timestamp_ms,
        from_agent: meta.from_agent,
        from_module: meta.from_module,
        from_node: meta.from_node,
        to_agent: meta.to_agent,
        to_module: meta.to_module,
        to_node: meta.to_node,
        goal_id: meta.goal_id,
        deadline_ms: meta.deadline_ms,
        payload_type: ALERT_PAYLOAD_TYPE,
        payload: &payload,
    };
    encode_tcmp(&env, out).map_err(EdgeError::from)
}

/// Men-decode dan memverifikasi frame TCMP alert (magic, versi, kind, tipe, CRC32, payload).
pub fn decode_alert_tcmp(input: &[u8]) -> Result<(DecodedAlert<'_>, usize), EdgeError> {
    let (envelope, consumed) = decode_tcmp(input)?;
    if envelope.kind != TcmpKind::Event {
        return Err(EdgeError::UnexpectedKind);
    }
    if envelope.payload_type != ALERT_PAYLOAD_TYPE {
        return Err(EdgeError::UnexpectedPayloadType);
    }
    let alert = decode_alert_payload(envelope.payload)?;
    Ok((DecodedAlert { envelope, alert }, consumed))
}
