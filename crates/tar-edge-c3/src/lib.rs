//! TAR Edge profile A (ESP32-C3) host-testable logic (`#![no_std]`, zero-heap).
//!
//! Crate ini memisahkan logika yang dapat diuji di host dari HAL/board:
//! loop refleks `TRS` (threshold + hysteresis), frame alert `TCMP` tervalidasi CRC32,
//! runtime `SleepUntil` di atas `tar-core`, dan perencana deep sleep RTC.

#![no_std]
#![forbid(unsafe_code)]

pub mod alert;
pub mod runtime;
pub mod sleep;
pub mod trace;
pub mod trs;

pub use alert::{
    decode_alert_payload, decode_alert_tcmp, encode_alert_payload, encode_alert_tcmp, AlertMeta,
    DecodedAlert, ALERT_FRAME_MAX_LEN, ALERT_PAYLOAD_LEN, ALERT_PAYLOAD_TYPE,
    ALERT_PAYLOAD_VERSION,
};
pub use runtime::{enqueue_sample, EdgeExecutor, EdgeState, EDGE_STATE_LEN, EDGE_TIMER_DOMAIN};
pub use sleep::{plan_sleep, validate_wake_at, SleepPlan, SleepRequest};
pub use tar_core::TarError;
pub use tar_wire::WireError;
pub use trs::{
    AlertEvent, ReflexConfig, ReflexDecision, ReflexEngine, ReflexState, DEFAULT_HYSTERESIS_CD,
    DEFAULT_THRESHOLD_CD,
};

/// Banner yang dicetak firmware saat boot.
pub const BANNER: &str = "TAR-EDGE-C3";

/// Error gabungan lapisan edge.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum EdgeError {
    /// Error dari `tar-core` (config/scheduling/storage).
    Tar(TarError),
    /// Error codec biner `tar-wire` (magic/versi/CRC/panjang).
    Wire(WireError),
    /// Payload alert tidak valid (versi/ukuran/field).
    MalformedPayload,
    /// `payload_type` bukan alert TRS.
    UnexpectedPayloadType,
    /// `TcmpKind` bukan `Event`.
    UnexpectedKind,
}

impl From<TarError> for EdgeError {
    fn from(value: TarError) -> Self {
        Self::Tar(value)
    }
}

impl From<WireError> for EdgeError {
    fn from(value: WireError) -> Self {
        Self::Wire(value)
    }
}
