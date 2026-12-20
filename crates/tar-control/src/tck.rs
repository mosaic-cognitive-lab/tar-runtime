//! TCK: policy immutable, registry modul, dan routing jalur kognisi.

use tar_core::{AgentId, CapabilityId, TarError};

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
}
