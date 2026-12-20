use tar_control::plane::{ControlPlane, RouteRequest};
use tar_control::tck::{CognitivePath, ModuleEntry, ModuleState, Policy, PolicyRule, RouteHint};
use tar_control::tgm::GoalId;
use tar_control::tmr::{ModelId, ResourceBudget, ResourceRequirement, Specialist};
use tar_core::{AgentId, CapabilityId, ModuleId, NodeId, TarError};

struct MockModule {
    id: u16,
    path: CognitivePath,
    node: u16,
}

impl MockModule {
    fn entry(&self, state: ModuleState) -> ModuleEntry {
        ModuleEntry {
            module: ModuleId(self.id),
            path: self.path,
            node: NodeId(self.node),
            state,
        }
    }
}

fn specialist(model: u16, module: u16, path: CognitivePath, capability: u16) -> Specialist {
    Specialist {
        model: ModelId(model),
        module: ModuleId(module),
        path,
        capability: CapabilityId(capability),
        needs: ResourceRequirement {
            memory_bytes: 10,
            latency_ms: 10,
        },
        available: true,
    }
}

fn budget() -> ResourceBudget {
    ResourceBudget {
        available_memory_bytes: 100,
        max_latency_ms: 100,
    }
}

fn request(agent: u64, capability: u16, hint: RouteHint) -> RouteRequest {
    RouteRequest {
        agent: AgentId(agent),
        capability: CapabilityId(capability),
        hint,
    }
}

fn policy() -> Policy<1> {
    Policy::<1>::new(&[PolicyRule {
        agent: AgentId(1),
        capability: CapabilityId(10),
    }])
    .unwrap()
}

#[test]
fn routes_each_hint_to_its_mock_module() {
    let mut plane = ControlPlane::<1, 3, 2, 3>::new(policy());
    let mocks = [
        MockModule {
            id: 1,
            path: CognitivePath::Fast,
            node: 11,
        },
        MockModule {
            id: 2,
            path: CognitivePath::Predictive,
            node: 12,
        },
        MockModule {
            id: 3,
            path: CognitivePath::Deliberative,
            node: 13,
        },
    ];
    for (mock, model) in mocks.iter().zip([1u16, 2, 3]) {
        plane
            .modules_mut()
            .register(mock.entry(ModuleState::Enabled))
            .unwrap();
        plane
            .models_mut()
            .register(specialist(model, mock.id, mock.path, 10))
            .unwrap();
    }
    let goal = plane.goals_mut().create_goal(1).unwrap();
    let fast = plane
        .route(request(1, 10, RouteHint::Routine), budget(), Some(goal))
        .unwrap();
    assert_eq!(
        (fast.path, fast.module, fast.model, fast.node),
        (CognitivePath::Fast, ModuleId(1), ModelId(1), NodeId(11))
    );
    let predictive = plane
        .route(request(1, 10, RouteHint::Anticipatable), budget(), None)
        .unwrap();
    assert_eq!(predictive.module, ModuleId(2));
    let deliberative = plane
        .route(request(1, 10, RouteHint::Complex), budget(), None)
        .unwrap();
    assert_eq!(deliberative.module, ModuleId(3));
}

#[test]
fn policy_denies_before_module_lookup() {
    let plane = ControlPlane::<0, 0, 0, 0>::new(Policy::<0>::empty());
    assert_eq!(
        plane
            .route(request(1, 10, RouteHint::Routine), budget(), None)
            .unwrap_err(),
        TarError::PermissionDenied
    );
}

#[test]
fn disabled_module_and_invalid_goal_are_reported() {
    let mut plane = ControlPlane::<1, 1, 1, 1>::new(policy());
    plane
        .modules_mut()
        .register(
            MockModule {
                id: 1,
                path: CognitivePath::Fast,
                node: 11,
            }
            .entry(ModuleState::Enabled),
        )
        .unwrap();
    plane
        .models_mut()
        .register(specialist(1, 1, CognitivePath::Fast, 10))
        .unwrap();
    let goal = plane.goals_mut().create_goal(0).unwrap();
    plane.goals_mut().fail(goal).unwrap();
    assert_eq!(
        plane
            .route(request(1, 10, RouteHint::Routine), budget(), Some(goal))
            .unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        plane
            .route(
                request(1, 10, RouteHint::Routine),
                budget(),
                Some(GoalId(9))
            )
            .unwrap_err(),
        TarError::NotFound
    );
    plane
        .modules_mut()
        .set_state(ModuleId(1), ModuleState::Disabled)
        .unwrap();
    assert_eq!(
        plane
            .route(request(1, 10, RouteHint::Routine), budget(), None)
            .unwrap_err(),
        TarError::Unavailable
    );
}

#[test]
fn missing_module_or_model_is_not_found() {
    let mut plane = ControlPlane::<1, 1, 1, 1>::new(policy());
    assert_eq!(
        plane
            .route(request(1, 10, RouteHint::Routine), budget(), None)
            .unwrap_err(),
        TarError::NotFound
    );
    plane
        .modules_mut()
        .register(
            MockModule {
                id: 1,
                path: CognitivePath::Fast,
                node: 11,
            }
            .entry(ModuleState::Enabled),
        )
        .unwrap();
    assert_eq!(
        plane
            .route(request(1, 10, RouteHint::Routine), budget(), None)
            .unwrap_err(),
        TarError::NotFound
    );
}

#[test]
fn budget_exceeded_and_goal_precedence_are_reported() {
    let mut plane = ControlPlane::<1, 1, 1, 1>::new(policy());
    plane
        .modules_mut()
        .register(
            MockModule {
                id: 1,
                path: CognitivePath::Fast,
                node: 11,
            }
            .entry(ModuleState::Enabled),
        )
        .unwrap();
    plane
        .models_mut()
        .register(Specialist {
            needs: ResourceRequirement {
                memory_bytes: 200,
                latency_ms: 10,
            },
            ..specialist(1, 1, CognitivePath::Fast, 10)
        })
        .unwrap();
    assert_eq!(
        plane
            .route(request(1, 10, RouteHint::Routine), budget(), None)
            .unwrap_err(),
        TarError::BudgetExceeded
    );

    let goal = plane.goals_mut().create_goal(0).unwrap();
    plane.goals_mut().fail(goal).unwrap();
    // Goal terminal dicek sebelum policy: agen 9 tidak diizinkan, error tetap InvalidInput.
    assert_eq!(
        plane
            .route(request(9, 99, RouteHint::Routine), budget(), Some(goal))
            .unwrap_err(),
        TarError::InvalidInput
    );
}
