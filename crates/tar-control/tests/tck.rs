use tar_control::tck::{CognitivePath, Policy, PolicyRule, RouteHint};
use tar_core::{AgentId, CapabilityId, TarError};

fn rule(agent: u64, capability: u16) -> PolicyRule {
    PolicyRule {
        agent: AgentId(agent),
        capability: CapabilityId(capability),
    }
}

#[test]
fn policy_allows_only_listed_pairs() {
    let policy = Policy::<4>::new(&[rule(1, 10), rule(2, 20)]).unwrap();
    assert!(policy.is_allowed(AgentId(1), CapabilityId(10)));
    assert!(policy.is_allowed(AgentId(2), CapabilityId(20)));
    assert!(!policy.is_allowed(AgentId(1), CapabilityId(20)));
    assert!(!policy.is_allowed(AgentId(3), CapabilityId(10)));
    assert_eq!(policy.len(), 2);
}

#[test]
fn policy_zero_capacity_is_deny_all() {
    let policy = Policy::<0>::new(&[]).unwrap();
    assert!(!policy.is_allowed(AgentId(1), CapabilityId(10)));
    assert_eq!(
        Policy::<0>::new(&[rule(1, 10)]).unwrap_err(),
        TarError::CapacityExceeded
    );
}

#[test]
fn policy_rejects_duplicates_and_overflow() {
    assert_eq!(
        Policy::<4>::new(&[rule(1, 10), rule(1, 10)]).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        Policy::<1>::new(&[rule(1, 10), rule(2, 20)]).unwrap_err(),
        TarError::CapacityExceeded
    );
}

#[test]
fn route_hint_maps_to_cognitive_path() {
    assert_eq!(RouteHint::Routine.path(), CognitivePath::Fast);
    assert_eq!(RouteHint::Anticipatable.path(), CognitivePath::Predictive);
    assert_eq!(RouteHint::Complex.path(), CognitivePath::Deliberative);
}

use tar_control::tck::{ModuleEntry, ModuleRegistry, ModuleState};
use tar_core::{ModuleId, NodeId};

fn entry(id: u16, path: CognitivePath, state: ModuleState) -> ModuleEntry {
    ModuleEntry {
        module: ModuleId(id),
        path,
        node: NodeId(7),
        state,
    }
}

#[test]
fn registry_rejects_duplicate_and_overflow() {
    let mut registry = ModuleRegistry::<2>::new();
    registry
        .register(entry(1, CognitivePath::Fast, ModuleState::Enabled))
        .unwrap();
    assert_eq!(
        registry
            .register(entry(1, CognitivePath::Predictive, ModuleState::Enabled))
            .unwrap_err(),
        TarError::InvalidInput
    );
    registry
        .register(entry(2, CognitivePath::Fast, ModuleState::Enabled))
        .unwrap();
    assert_eq!(
        registry
            .register(entry(3, CognitivePath::Fast, ModuleState::Enabled))
            .unwrap_err(),
        TarError::CapacityExceeded
    );
    assert_eq!(registry.get(ModuleId(1)).unwrap().path, CognitivePath::Fast);
}

#[test]
fn registry_zero_capacity_rejects_registration() {
    let mut registry = ModuleRegistry::<0>::new();
    assert_eq!(
        registry
            .register(entry(1, CognitivePath::Fast, ModuleState::Enabled))
            .unwrap_err(),
        TarError::CapacityExceeded
    );
    assert_eq!(
        registry.route(CognitivePath::Fast).unwrap_err(),
        TarError::NotFound
    );
}

#[test]
fn registry_lifecycle_transitions_are_explicit() {
    let mut registry = ModuleRegistry::<1>::new();
    registry
        .register(entry(1, CognitivePath::Fast, ModuleState::Enabled))
        .unwrap();
    assert_eq!(
        registry.set_state(ModuleId(1), ModuleState::Enabled),
        Ok(())
    );
    assert_eq!(
        registry.set_state(ModuleId(1), ModuleState::Disabled),
        Ok(())
    );
    assert_eq!(
        registry
            .set_state(ModuleId(1), ModuleState::Faulted)
            .unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        registry.set_state(ModuleId(1), ModuleState::Enabled),
        Ok(())
    );
    assert_eq!(
        registry.set_state(ModuleId(1), ModuleState::Faulted),
        Ok(())
    );
    assert_eq!(
        registry
            .set_state(ModuleId(1), ModuleState::Enabled)
            .unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        registry.set_state(ModuleId(1), ModuleState::Disabled),
        Ok(())
    );
    assert_eq!(
        registry
            .set_state(ModuleId(9), ModuleState::Enabled)
            .unwrap_err(),
        TarError::NotFound
    );
}

#[test]
fn registry_route_reports_enabled_unavailable_and_not_found() {
    let mut registry = ModuleRegistry::<3>::new();
    registry
        .register(entry(2, CognitivePath::Fast, ModuleState::Disabled))
        .unwrap();
    registry
        .register(entry(1, CognitivePath::Fast, ModuleState::Enabled))
        .unwrap();
    registry
        .register(entry(3, CognitivePath::Predictive, ModuleState::Enabled))
        .unwrap();
    assert_eq!(
        registry.route(CognitivePath::Fast).unwrap().module,
        ModuleId(1)
    );
    registry
        .set_state(ModuleId(1), ModuleState::Disabled)
        .unwrap();
    assert_eq!(
        registry.route(CognitivePath::Fast).unwrap_err(),
        TarError::Unavailable
    );
    assert_eq!(
        registry.route(CognitivePath::Deliberative).unwrap_err(),
        TarError::NotFound
    );
}

#[test]
fn registry_route_tie_breaks_by_lowest_module_id() {
    let mut registry = ModuleRegistry::<2>::new();
    // Didaftarkan terbalik: modul 2 dulu, lalu modul 1.
    // Tie-break harus ModuleId terkecil (1), bukan urutan registrasi (2).
    registry
        .register(entry(2, CognitivePath::Fast, ModuleState::Enabled))
        .unwrap();
    registry
        .register(entry(1, CognitivePath::Fast, ModuleState::Enabled))
        .unwrap();
    assert_eq!(
        registry.route(CognitivePath::Fast).unwrap().module,
        ModuleId(1)
    );
}
