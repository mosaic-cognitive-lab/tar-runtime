//! Control plane: integrasi TCK, TGM, dan TMR.

use tar_core::{AgentId, CapabilityId, ModuleId, NodeId, TarError};

use crate::tck::{CognitivePath, ModuleRegistry, Policy, RouteHint};
use crate::tgm::{GoalId, GoalManager};
use crate::tmr::{ModelCatalog, ModelId, ResourceBudget};

/// Permintaan routing dari pemanggil.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct RouteRequest {
    pub agent: AgentId,
    pub capability: CapabilityId,
    pub hint: RouteHint,
}

/// Keputusan routing: jalur, model, modul, node, dan goal opsional.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct RouteDecision {
    pub path: CognitivePath,
    pub model: ModelId,
    pub module: ModuleId,
    pub node: NodeId,
    pub goal: Option<GoalId>,
}

/// Kontrol inti yang menyatukan policy, registry, goal, dan katalog model.
pub struct ControlPlane<
    const MAX_RULES: usize,
    const MAX_MODULES: usize,
    const MAX_GOALS: usize,
    const MAX_MODELS: usize,
> {
    policy: Policy<MAX_RULES>,
    modules: ModuleRegistry<MAX_MODULES>,
    goals: GoalManager<MAX_GOALS>,
    models: ModelCatalog<MAX_MODELS>,
}

impl<
        const MAX_RULES: usize,
        const MAX_MODULES: usize,
        const MAX_GOALS: usize,
        const MAX_MODELS: usize,
    > ControlPlane<MAX_RULES, MAX_MODULES, MAX_GOALS, MAX_MODELS>
{
    /// Plane baru dengan policy immutable; komponen lain kosong.
    pub fn new(policy: Policy<MAX_RULES>) -> Self {
        Self {
            policy,
            modules: ModuleRegistry::new(),
            goals: GoalManager::new(),
            models: ModelCatalog::new(),
        }
    }

    /// Policy immutable (tanpa aksesor mutasi).
    pub fn policy(&self) -> &Policy<MAX_RULES> {
        &self.policy
    }

    /// Registry modul.
    pub fn modules(&self) -> &ModuleRegistry<MAX_MODULES> {
        &self.modules
    }

    /// Registry modul (mutabel).
    pub fn modules_mut(&mut self) -> &mut ModuleRegistry<MAX_MODULES> {
        &mut self.modules
    }

    /// Goal manager.
    pub fn goals(&self) -> &GoalManager<MAX_GOALS> {
        &self.goals
    }

    /// Goal manager (mutabel).
    pub fn goals_mut(&mut self) -> &mut GoalManager<MAX_GOALS> {
        &mut self.goals
    }

    /// Katalog model.
    pub fn models(&self) -> &ModelCatalog<MAX_MODELS> {
        &self.models
    }

    /// Katalog model (mutabel).
    pub fn models_mut(&mut self) -> &mut ModelCatalog<MAX_MODELS> {
        &mut self.models
    }

    /// Merutekan permintaan: validasi goal, cek policy, pilih modul, pilih model.
    pub fn route(
        &self,
        request: RouteRequest,
        budget: ResourceBudget,
        goal: Option<GoalId>,
    ) -> Result<RouteDecision, TarError> {
        if let Some(goal_id) = goal {
            let record = self.goals.get(goal_id).ok_or(TarError::NotFound)?;
            if record.state.is_terminal() {
                return Err(TarError::InvalidInput);
            }
        }
        if !self.policy.is_allowed(request.agent, request.capability) {
            return Err(TarError::PermissionDenied);
        }
        let path = request.hint.path();
        let module = self.modules.route(path)?;
        let specialist = self
            .models
            .select(path, request.capability, module.module, budget)?;
        Ok(RouteDecision {
            path,
            model: specialist.model,
            module: module.module,
            node: module.node,
            goal,
        })
    }
}
