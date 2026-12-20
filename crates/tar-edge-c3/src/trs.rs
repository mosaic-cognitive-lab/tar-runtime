//! Loop refleks `TRS`: threshold + hysteresis dalam centi-derajat (integer, zero-heap).

use tar_core::TarError;

/// Threshold default 30.00 C (3000 centi-derajat).
pub const DEFAULT_THRESHOLD_CD: i16 = 3000;
/// Hysteresis default 2.00 C (200 centi-derajat).
pub const DEFAULT_HYSTERESIS_CD: i16 = 200;

/// Konfigurasi refleks. `hysteresis_cd >= 0` dan `threshold_cd - hysteresis_cd` harus masuk `i16`.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ReflexConfig {
    pub threshold_cd: i16,
    pub hysteresis_cd: i16,
}

impl ReflexConfig {
    /// Membuat konfigurasi mentah; validasi dilakukan oleh [`ReflexConfig::validate`].
    pub const fn new(threshold_cd: i16, hysteresis_cd: i16) -> Self {
        Self {
            threshold_cd,
            hysteresis_cd,
        }
    }

    /// Memvalidasi konfigurasi; gagal eksplisit dengan `InvalidInput`.
    pub fn validate(self) -> Result<Self, TarError> {
        if self.hysteresis_cd < 0 {
            return Err(TarError::InvalidInput);
        }
        self.threshold_cd
            .checked_sub(self.hysteresis_cd)
            .ok_or(TarError::InvalidInput)?;
        Ok(self)
    }

    /// Level pelepasan (`threshold - hysteresis`) setelah tervalidasi.
    pub fn release_level_cd(self) -> i16 {
        self.threshold_cd - self.hysteresis_cd
    }
}

/// State refleks yang dipersistenkan: hanya dua state.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ReflexState {
    Normal,
    Alerted,
}

/// Kejadian alert untuk satu crossing `Normal -> Alerted`.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct AlertEvent {
    pub sample_cd: i16,
    pub threshold_cd: i16,
    pub hysteresis_cd: i16,
    pub sequence: u32,
}

/// Hasil deterministik satu pengamatan sampel.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ReflexDecision {
    pub state: ReflexState,
    pub alert: Option<AlertEvent>,
}

/// Mesin refleks threshold/hysteresis deterministik.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ReflexEngine {
    config: ReflexConfig,
    state: ReflexState,
    sample_count: u64,
    alert_count: u32,
}

impl ReflexEngine {
    /// Membuat mesin baru dalam state `Normal`.
    pub fn new(config: ReflexConfig) -> Result<Self, TarError> {
        Ok(Self {
            config: config.validate()?,
            state: ReflexState::Normal,
            sample_count: 0,
            alert_count: 0,
        })
    }

    /// Memulihkan mesin dari state durabel (mis. setelah reboot).
    pub fn restore(
        config: ReflexConfig,
        state: ReflexState,
        sample_count: u64,
        alert_count: u32,
    ) -> Result<Self, TarError> {
        Ok(Self {
            config: config.validate()?,
            state,
            sample_count,
            alert_count,
        })
    }

    pub const fn config(&self) -> ReflexConfig {
        self.config
    }

    pub const fn state(&self) -> ReflexState {
        self.state
    }

    pub const fn sample_count(&self) -> u64 {
        self.sample_count
    }

    pub const fn alert_count(&self) -> u32 {
        self.alert_count
    }

    /// Mengamati satu sampel. `Normal -> Alerted` saat `sample >= threshold`,
    /// `Alerted -> Normal` hanya saat `sample <= threshold - hysteresis`.
    pub fn observe(&mut self, sample_cd: i16) -> ReflexDecision {
        self.sample_count = self.sample_count.saturating_add(1);
        let mut alert = None;
        match self.state {
            ReflexState::Normal => {
                if sample_cd >= self.config.threshold_cd {
                    self.state = ReflexState::Alerted;
                    self.alert_count = self.alert_count.saturating_add(1);
                    alert = Some(AlertEvent {
                        sample_cd,
                        threshold_cd: self.config.threshold_cd,
                        hysteresis_cd: self.config.hysteresis_cd,
                        sequence: self.alert_count,
                    });
                }
            }
            ReflexState::Alerted => {
                if sample_cd <= self.config.release_level_cd() {
                    self.state = ReflexState::Normal;
                }
            }
        }
        ReflexDecision {
            state: self.state,
            alert,
        }
    }
}
