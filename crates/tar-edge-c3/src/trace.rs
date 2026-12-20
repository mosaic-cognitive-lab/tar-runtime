//! Trace sampel sintetis deterministik yang dipakai bersama oleh firmware dan host test.

use crate::trs::{ReflexConfig, ReflexState};

/// Threshold trace 30.00 C.
pub const TRACE_THRESHOLD_CD: i16 = 3000;
/// Hysteresis trace 2.00 C (level pelepasan 28.00 C).
pub const TRACE_HYSTERESIS_CD: i16 = 200;

/// 10 sampel sintetis (centi-derajat):
/// Normal (22.00, 28.50), alert exact+ (30.40), tetap alert (35.00, 34.00),
/// band hysteresis tanpa chatter (29.00, 28.10), release (26.00), alert exact threshold
/// (30.00) dan tetap alert (31.00).
pub const SAMPLE_TRACE_CD: [i16; 10] = [2200, 2850, 3040, 3500, 3400, 2900, 2810, 2600, 3000, 3100];

/// Sampel yang wajib memicu alert (urutan sama dengan `sequence` 1 dan 2).
pub const EXPECTED_ALERT_SAMPLES_CD: [i16; 2] = [3040, 3000];

/// State akhir yang diharapkan setelah trace.
pub const EXPECTED_FINAL_STATE: ReflexState = ReflexState::Alerted;

/// Konfigurasi TRS default untuk trace.
pub const fn trace_config() -> ReflexConfig {
    ReflexConfig::new(TRACE_THRESHOLD_CD, TRACE_HYSTERESIS_CD)
}
