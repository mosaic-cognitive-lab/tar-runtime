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
