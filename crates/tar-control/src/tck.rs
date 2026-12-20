//! TCK: policy immutable, registry modul, dan routing jalur kognisi.

use tar_core::{AgentId, CapabilityId, ModuleId, NodeId, TarError};

/// Tiga jalur kognisi: refleks cepat, prediksi, dan deliberasi.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum CognitivePath {
    Fast,
    Predictive,
    Deliberative,
}

/// Petunjuk jenis pemrosesan dari pemanggil.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum RouteHint {
    Routine,
    Anticipatable,
    Complex,
}

impl RouteHint {
    /// Jalur kognisi yang dituju petunjuk ini.
    pub const fn path(self) -> CognitivePath {
        match self {
            Self::Routine => CognitivePath::Fast,
            Self::Anticipatable => CognitivePath::Predictive,
            Self::Complex => CognitivePath::Deliberative,
        }
    }
}

/// Satu aturan allowlist: agen boleh memakai kapabilitas.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct PolicyRule {
    pub agent: AgentId,
    pub capability: CapabilityId,
}

/// Policy immutable: dibangun sekali, tanpa API mutasi.
#[derive(Debug)]
pub struct Policy<const MAX_RULES: usize> {
    rules: [Option<PolicyRule>; MAX_RULES],
    len: usize,
}

impl<const MAX_RULES: usize> Policy<MAX_RULES> {
    /// Policy kosong: default deny.
    pub const fn empty() -> Self {
        Self {
            rules: [None; MAX_RULES],
            len: 0,
        }
    }

    /// Membangun policy dari daftar aturan; duplikat ditolak.
    pub fn new(rules: &[PolicyRule]) -> Result<Self, TarError> {
        if rules.len() > MAX_RULES {
            return Err(TarError::CapacityExceeded);
        }
        let mut policy = Self::empty();
        for rule in rules {
            if policy.is_allowed(rule.agent, rule.capability) {
                return Err(TarError::InvalidInput);
            }
            policy.rules[policy.len] = Some(*rule);
            policy.len += 1;
        }
        Ok(policy)
    }

    /// Apakah agen diizinkan memakai kapabilitas ini.
    pub fn is_allowed(&self, agent: AgentId, capability: CapabilityId) -> bool {
        self.rules
            .iter()
            .flatten()
            .any(|r| r.agent == agent && r.capability == capability)
    }

    /// Jumlah aturan aktif.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Apakah policy tidak punya aturan (selalu deny).
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Status lifecycle modul kognitif.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ModuleState {
    Enabled,
    Disabled,
    Faulted,
}

/// Entri registry: satu instance modul kognitif pada satu node.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ModuleEntry {
    pub module: ModuleId,
    pub path: CognitivePath,
    pub node: NodeId,
    pub state: ModuleState,
}

/// Registry modul berkapasitas tetap dengan lifecycle eksplisit.
pub struct ModuleRegistry<const MAX_MODULES: usize> {
    entries: [Option<ModuleEntry>; MAX_MODULES],
}

impl<const MAX_MODULES: usize> ModuleRegistry<MAX_MODULES> {
    /// Registry kosong.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_MODULES],
        }
    }

    /// Mendaftarkan modul; duplikat `module` ditolak.
    pub fn register(&mut self, entry: ModuleEntry) -> Result<(), TarError> {
        if self.get(entry.module).is_some() {
            return Err(TarError::InvalidInput);
        }
        for slot in &mut self.entries {
            if slot.is_none() {
                *slot = Some(entry);
                return Ok(());
            }
        }
        Err(TarError::CapacityExceeded)
    }

    /// Mencari entri modul berdasarkan identitasnya.
    pub fn get(&self, module: ModuleId) -> Option<ModuleEntry> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.module == module)
            .copied()
    }

    /// Mengubah state lifecycle dengan transisi yang eksplisit.
    pub fn set_state(&mut self, module: ModuleId, next: ModuleState) -> Result<(), TarError> {
        for entry in self.entries.iter_mut().flatten() {
            if entry.module == module {
                if entry.state != next && !can_transition(entry.state, next) {
                    return Err(TarError::InvalidInput);
                }
                entry.state = next;
                return Ok(());
            }
        }
        Err(TarError::NotFound)
    }

    /// Modul `Enabled` dengan `ModuleId` terkecil pada jalur ini, atau error
    /// yang membedakan "tidak ada kandidat" dari "ada tetapi tidak tersedia".
    pub fn route(&self, path: CognitivePath) -> Result<ModuleEntry, TarError> {
        let mut matched = false;
        let mut best: Option<ModuleEntry> = None;
        for entry in self.entries.iter().flatten() {
            if entry.path != path {
                continue;
            }
            matched = true;
            if entry.state != ModuleState::Enabled {
                continue;
            }
            best = Some(match best {
                None => *entry,
                Some(current) if entry.module.0 < current.module.0 => *entry,
                Some(current) => current,
            });
        }
        match best {
            Some(entry) => Ok(entry),
            None if matched => Err(TarError::Unavailable),
            None => Err(TarError::NotFound),
        }
    }
}

impl<const MAX_MODULES: usize> Default for ModuleRegistry<MAX_MODULES> {
    fn default() -> Self {
        Self::new()
    }
}

/// Transisi lifecycle yang diizinkan.
pub const fn can_transition(from: ModuleState, to: ModuleState) -> bool {
    matches!(
        (from, to),
        (ModuleState::Enabled, ModuleState::Disabled)
            | (ModuleState::Enabled, ModuleState::Faulted)
            | (ModuleState::Disabled, ModuleState::Enabled)
            | (ModuleState::Faulted, ModuleState::Disabled)
    )
}
