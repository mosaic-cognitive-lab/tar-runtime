//! Kontrol inti TAR-0 (`#![no_std]`, zero-heap, `#![forbid(unsafe_code)]`).

#![no_std]
#![forbid(unsafe_code)]

pub mod plane;
pub mod tck;
pub mod tgm;
pub mod tmr;

pub use plane::{ControlPlane, RouteDecision, RouteRequest};
pub use tck::{
    CognitivePath, ModuleEntry, ModuleRegistry, ModuleState, Policy, PolicyRule, RouteHint,
};
pub use tgm::{GoalId, GoalManager, GoalRecord, GoalState};
pub use tmr::{ModelCatalog, ModelId, ResourceBudget, ResourceRequirement, Specialist};
