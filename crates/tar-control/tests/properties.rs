//! Properti exhaustive kecil untuk tar-control. Setiap tes dinamai `prop_*`.

use tar_control::tck::{CognitivePath, Policy, PolicyRule};
use tar_control::tgm::{GoalId, GoalManager, GoalState};
use tar_control::tmr::{ModelCatalog, ModelId, ResourceBudget, ResourceRequirement, Specialist};
use tar_core::{AgentId, CapabilityId, ModuleId, TarError};

#[test]
fn prop_policy_default_deny() {
    let agents = [AgentId(1), AgentId(2), AgentId(3)];
    let caps = [CapabilityId(10), CapabilityId(20), CapabilityId(30)];
    let pairs = [
        (agents[0], caps[0]),
        (agents[1], caps[1]),
        (agents[2], caps[2]),
        (agents[0], caps[1]),
    ];
    for first in 0..=pairs.len() {
        for second in first..=pairs.len() {
            let mut rules = [PolicyRule {
                agent: AgentId(0),
                capability: CapabilityId(0),
            }; 2];
            let mut len = 0;
            if first < pairs.len() {
                rules[len] = PolicyRule {
                    agent: pairs[first].0,
                    capability: pairs[first].1,
                };
                len += 1;
            }
            if second < pairs.len() && second != first {
                rules[len] = PolicyRule {
                    agent: pairs[second].0,
                    capability: pairs[second].1,
                };
                len += 1;
            }
            let policy = Policy::<2>::new(&rules[..len]).unwrap();
            for &agent in &agents {
                for &cap in &caps {
                    let expected = rules[..len]
                        .iter()
                        .any(|r| r.agent == agent && r.capability == cap);
                    assert_eq!(
                        policy.is_allowed(agent, cap),
                        expected,
                        "rules {:?} query {:?} {:?}",
                        &rules[..len],
                        agent,
                        cap
                    );
                }
            }
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum Op {
    Create(u8),
    Sub(u64, u8),
    Start(u64),
    Progress(u64, u8),
    Complete(u64),
    Fail(u64),
}

fn apply(goals: &mut GoalManager<4>, op: Op) {
    match op {
        Op::Create(priority) => {
            let _ = goals.create_goal(priority);
        }
        Op::Sub(parent, priority) => {
            let _ = goals.add_subgoal(GoalId(parent), priority);
        }
        Op::Start(id) => {
            let _ = goals.start(GoalId(id));
        }
        Op::Progress(id, value) => {
            let _ = goals.set_progress(GoalId(id), value);
        }
        Op::Complete(id) => {
            let _ = goals.complete(GoalId(id));
        }
        Op::Fail(id) => {
            let _ = goals.fail(GoalId(id));
        }
    }
}

fn has_active_child(goals: &GoalManager<4>, id: GoalId) -> bool {
    let mut child = GoalId(1);
    while let Some(record) = goals.get(child) {
        if record.parent == Some(id)
            && matches!(record.state, GoalState::Pending | GoalState::Active)
        {
            return true;
        }
        child = GoalId(child.0 + 1);
    }
    false
}

fn check_goal_invariants(goals: &GoalManager<4>, ops: &[Op]) {
    let mut count = 0usize;
    let mut id = GoalId(1);
    while let Some(record) = goals.get(id) {
        count += 1;
        assert!(
            record.progress <= 100,
            "progress {} for {:?} after {:?}",
            record.progress,
            record.id,
            ops
        );
        if record.state == GoalState::Done {
            assert_eq!(record.progress, 100, "done progress after {:?}", ops);
            assert!(
                !has_active_child(goals, record.id),
                "done {:?} with active child after {:?}",
                record.id,
                ops
            );
        }
        if let Some(parent) = record.parent {
            assert!(
                parent.0 < record.id.0,
                "cycle at {:?} after {:?}",
                record.id,
                ops
            );
        }
        id = GoalId(id.0 + 1);
    }
    assert!(count <= 4);
    if let Some(ready) = goals.next_ready() {
        let record = goals.get(ready).unwrap();
        assert!(matches!(
            record.state,
            GoalState::Pending | GoalState::Active
        ));
        assert!(!has_active_child(goals, ready));
    }
}

#[test]
fn prop_goal_tree_invariants() {
    let mut alphabet = [Op::Create(0); 44];
    let mut len = 0;
    for priority in [0u8, 5] {
        alphabet[len] = Op::Create(priority);
        len += 1;
        for id in 1..=3u64 {
            for op in [
                Op::Sub(id, priority),
                Op::Start(id),
                Op::Fail(id),
                Op::Complete(id),
            ] {
                alphabet[len] = op;
                len += 1;
            }
            for progress in [0u8, 50, 100] {
                alphabet[len] = Op::Progress(id, progress);
                len += 1;
            }
        }
    }
    let alphabet = &alphabet[..len];
    for &first in alphabet {
        for &second in alphabet {
            for &third in alphabet {
                let mut goals = GoalManager::<4>::new();
                apply(&mut goals, first);
                check_goal_invariants(&goals, &[first]);
                apply(&mut goals, second);
                check_goal_invariants(&goals, &[first, second]);
                apply(&mut goals, third);
                check_goal_invariants(&goals, &[first, second, third]);

                let mut replay = GoalManager::<4>::new();
                apply(&mut replay, first);
                apply(&mut replay, second);
                apply(&mut replay, third);
                assert_eq!(goals.next_ready(), replay.next_ready());
            }
        }
    }
}

#[test]
fn prop_model_selection_deterministic() {
    let pool = [
        Specialist {
            model: ModelId(1),
            module: ModuleId(1),
            path: CognitivePath::Fast,
            capability: CapabilityId(10),
            needs: ResourceRequirement {
                memory_bytes: 10,
                latency_ms: 5,
            },
            available: true,
        },
        Specialist {
            model: ModelId(2),
            module: ModuleId(1),
            path: CognitivePath::Fast,
            capability: CapabilityId(10),
            needs: ResourceRequirement {
                memory_bytes: 10,
                latency_ms: 5,
            },
            available: true,
        },
        Specialist {
            model: ModelId(3),
            module: ModuleId(1),
            path: CognitivePath::Fast,
            capability: CapabilityId(10),
            needs: ResourceRequirement {
                memory_bytes: 5,
                latency_ms: 9,
            },
            available: true,
        },
        Specialist {
            model: ModelId(4),
            module: ModuleId(1),
            path: CognitivePath::Fast,
            capability: CapabilityId(10),
            needs: ResourceRequirement {
                memory_bytes: 1,
                latency_ms: 1,
            },
            available: false,
        },
    ];
    let budget = ResourceBudget {
        available_memory_bytes: 20,
        max_latency_ms: 20,
    };
    for a in 0..pool.len() {
        for b in 0..pool.len() {
            for c in 0..pool.len() {
                let picks = [a, b, c];
                let mut x = ModelCatalog::<3>::new();
                let mut y = ModelCatalog::<3>::new();
                for &idx in &picks {
                    let _ = x.register(pool[idx]);
                }
                for &idx in &[c, a, b] {
                    let _ = y.register(pool[idx]);
                }
                let rx = x.select(CognitivePath::Fast, CapabilityId(10), ModuleId(1), budget);
                let ry = y.select(CognitivePath::Fast, CapabilityId(10), ModuleId(1), budget);
                assert_eq!(rx.as_ref().map(|s| s.model), ry.as_ref().map(|s| s.model));

                let any_available = picks.iter().any(|&i| pool[i].available);
                let any_in_budget = picks.iter().any(|&i| {
                    pool[i].available
                        && pool[i].needs.memory_bytes <= budget.available_memory_bytes
                        && pool[i].needs.latency_ms <= budget.max_latency_ms
                });
                match (any_available, any_in_budget) {
                    (false, _) => assert_eq!(rx.unwrap_err(), TarError::Unavailable),
                    (true, false) => assert_eq!(rx.unwrap_err(), TarError::BudgetExceeded),
                    (true, true) => {
                        let chosen = rx.unwrap();
                        let chosen_key = (
                            chosen.needs.memory_bytes,
                            chosen.needs.latency_ms,
                            chosen.model.0,
                        );
                        for &idx in &picks {
                            let candidate = pool[idx];
                            if candidate.available
                                && candidate.needs.memory_bytes <= budget.available_memory_bytes
                                && candidate.needs.latency_ms <= budget.max_latency_ms
                            {
                                assert!(
                                    chosen_key
                                        <= (
                                            candidate.needs.memory_bytes,
                                            candidate.needs.latency_ms,
                                            candidate.model.0
                                        )
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
