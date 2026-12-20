//! TMR: katalog spesialis dan pemilihan model berbasis resource.

use crate::tck::CognitivePath;
use tar_core::{CapabilityId, ModuleId, TarError};

/// Identitas model/spesialis yang terdaftar statis.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ModelId(pub u16);

/// Kebutuhan resource satu spesialis.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ResourceRequirement {
    pub memory_bytes: u32,
    pub latency_ms: u32,
}

/// Anggaran resource tempat pemilihan dilakukan.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ResourceBudget {
    pub available_memory_bytes: u32,
    pub max_latency_ms: u32,
}

/// Satu spesialis: model, modul, jalur, kapabilitas, resource, ketersediaan.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Specialist {
    pub model: ModelId,
    pub module: ModuleId,
    pub path: CognitivePath,
    pub capability: CapabilityId,
    pub needs: ResourceRequirement,
    pub available: bool,
}

/// Katalog spesialis berkapasitas tetap (zero-heap).
pub struct ModelCatalog<const MAX_MODELS: usize> {
    entries: [Option<Specialist>; MAX_MODELS],
}

impl<const MAX_MODELS: usize> ModelCatalog<MAX_MODELS> {
    /// Katalog kosong.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_MODELS],
        }
    }

    /// Mendaftarkan spesialis; duplikat `model` ditolak.
    pub fn register(&mut self, specialist: Specialist) -> Result<(), TarError> {
        if self.get(specialist.model).is_some() {
            return Err(TarError::InvalidInput);
        }
        for slot in &mut self.entries {
            if slot.is_none() {
                *slot = Some(specialist);
                return Ok(());
            }
        }
        Err(TarError::CapacityExceeded)
    }

    /// Menandai model tersedia atau tidak.
    pub fn set_available(&mut self, model: ModelId, available: bool) -> Result<(), TarError> {
        for slot in &mut self.entries {
            if let Some(entry) = slot {
                if entry.model == model {
                    entry.available = available;
                    return Ok(());
                }
            }
        }
        Err(TarError::NotFound)
    }

    /// Snapshot spesialis berdasarkan ID model.
    pub fn get(&self, model: ModelId) -> Option<Specialist> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.model == model)
            .copied()
    }

    /// Memilih spesialis terbaik yang cocok path/kapabilitas/modul dan muat
    /// di budget: memory terkecil, lalu latency terkecil, lalu `ModelId` terkecil.
    pub fn select(
        &self,
        path: CognitivePath,
        capability: CapabilityId,
        module: ModuleId,
        budget: ResourceBudget,
    ) -> Result<Specialist, TarError> {
        let mut matched = false;
        let mut available = false;
        let mut best: Option<Specialist> = None;
        for entry in self.entries.iter().flatten() {
            if entry.path != path || entry.capability != capability || entry.module != module {
                continue;
            }
            matched = true;
            if !entry.available {
                continue;
            }
            available = true;
            if entry.needs.memory_bytes > budget.available_memory_bytes
                || entry.needs.latency_ms > budget.max_latency_ms
            {
                continue;
            }
            best = Some(match best {
                None => *entry,
                Some(current) if rank(entry) < rank(&current) => *entry,
                Some(current) => current,
            });
        }
        if !matched {
            return Err(TarError::NotFound);
        }
        if !available {
            return Err(TarError::Unavailable);
        }
        best.ok_or(TarError::BudgetExceeded)
    }
}

impl<const MAX_MODELS: usize> Default for ModelCatalog<MAX_MODELS> {
    fn default() -> Self {
        Self::new()
    }
}

fn rank(s: &Specialist) -> (u32, u32, u16) {
    (s.needs.memory_bytes, s.needs.latency_ms, s.model.0)
}
