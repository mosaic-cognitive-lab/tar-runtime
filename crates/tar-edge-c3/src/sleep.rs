//! Perencana deep sleep RTC dan validasi deadline `SleepUntil`.

use tar_core::{AgentId, Lifecycle, PersistentStore, TarError, TimerId};

/// Keputusan kelistrikan node setelah pump: tetap terjaga atau masuk deep sleep sampai timer tertentu.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum SleepPlan {
    StayAwake,
    DeepSleep { wake_at_utc_ms: u64 },
}

/// Validasi deadline absolut: `wake_at` wajib lebih besar dari sekarang (`>`).
pub fn validate_wake_at(wake_at_utc_ms: u64, now_utc_ms: u64) -> Result<(), TarError> {
    if wake_at_utc_ms <= now_utc_ms {
        return Err(TarError::InvalidInput);
    }
    Ok(())
}

/// Permintaan `SleepUntil` tervalidasi (timer id + deadline absolut).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct SleepRequest {
    pub timer_id: TimerId,
    pub wake_at_utc_ms: u64,
}

impl SleepRequest {
    /// Membuat permintaan tidur; deadline `<= now` ditolak dengan `InvalidInput`.
    pub fn new(timer_id: TimerId, wake_at_utc_ms: u64, now_utc_ms: u64) -> Result<Self, TarError> {
        validate_wake_at(wake_at_utc_ms, now_utc_ms)?;
        Ok(Self {
            timer_id,
            wake_at_utc_ms,
        })
    }

    /// Memeriksa ulang deadline terhadap jam sekarang.
    pub fn validate_at(&self, now_utc_ms: u64) -> Result<(), TarError> {
        validate_wake_at(self.wake_at_utc_ms, now_utc_ms)
    }
}

/// Memilih rencana tidur dari timer agen yang sedang `Sleeping`.
///
/// Mengembalikan `DeepSleep` pada deadline timer pending paling awal. Bila ada timer yang
/// sudah jatuh tempo (`<= now`), kembalikan `StayAwake` agar scheduler mematerialisasinya
/// lebih dulu; bila tidak ada timer, `StayAwake`.
pub fn plan_sleep<const MAX_PAYLOAD: usize, S: PersistentStore<MAX_PAYLOAD>>(
    store: &S,
    agents: &[AgentId],
    now_utc_ms: u64,
) -> Result<SleepPlan, TarError> {
    let mut earliest: Option<u64> = None;
    for &agent_id in agents {
        let agent = match store.load_agent(agent_id) {
            Ok(agent) => agent,
            Err(TarError::NotFound) => continue,
            Err(err) => return Err(err),
        };
        if agent.lifecycle != Lifecycle::Sleeping {
            continue;
        }
        let Some(wake_at) = agent.wake_at_utc_ms else {
            continue;
        };
        if wake_at <= now_utc_ms {
            return Ok(SleepPlan::StayAwake);
        }
        earliest = Some(match earliest {
            Some(current) if current <= wake_at => current,
            _ => wake_at,
        });
    }
    Ok(match earliest {
        Some(wake_at_utc_ms) => SleepPlan::DeepSleep { wake_at_utc_ms },
        None => SleepPlan::StayAwake,
    })
}
