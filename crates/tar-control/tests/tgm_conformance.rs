//! Permanent production conformance tests for the accepted ADR-021 contract
//! (A2 + B1 + C1 + D1 + E1). These call the production `tar_control::tgm`
//! API directly; no model or test-only implementation is involved.
//!
//! Spec: crates/tar-control/PHASE-3B-SPEC.md
//! Guidance: ecosystem/docs/PHASE-3C-TGM-PRODUCTION.md (Stage 2)

use tar_control::tgm::{GoalManager, GoalState};
use tar_core::TarError;

/// A2 + B1: failing a parent leaves every descendant in its own state,
/// including Pending, Active, Done and Failed children.
#[test]
fn parent_failure_preserves_every_child_state() {
    let mut goals = GoalManager::<6>::new();
    let parent = goals.create_goal(0).unwrap();
    let pending = goals.add_subgoal(parent, 0).unwrap();
    let active = goals.add_subgoal(parent, 0).unwrap();
    let done = goals.add_subgoal(parent, 0).unwrap();
    let failed = goals.add_subgoal(parent, 0).unwrap();

    goals.start(active).unwrap();
    goals.complete(done).unwrap();
    goals.fail(failed).unwrap();
    goals.fail(parent).unwrap();

    assert_eq!(goals.get(parent).unwrap().state, GoalState::Failed);
    assert_eq!(goals.get(pending).unwrap().state, GoalState::Pending);
    assert_eq!(goals.get(active).unwrap().state, GoalState::Active);
    assert_eq!(goals.get(done).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(failed).unwrap().state, GoalState::Failed);
    assert_eq!(goals.get(done).unwrap().progress, 100);
}

/// B1: a Pending child can still start after its parent failed.
#[test]
fn pending_child_starts_after_parent_failure() {
    let mut goals = GoalManager::<3>::new();
    let parent = goals.create_goal(0).unwrap();
    let child = goals.add_subgoal(parent, 0).unwrap();
    goals.fail(parent).unwrap();

    goals.start(child).unwrap();
    assert_eq!(goals.get(child).unwrap().state, GoalState::Active);
    assert_eq!(goals.get(parent).unwrap().state, GoalState::Failed);
}

/// B1: an Active child can still complete after its parent failed.
#[test]
fn active_child_completes_after_parent_failure() {
    let mut goals = GoalManager::<3>::new();
    let parent = goals.create_goal(0).unwrap();
    let child = goals.add_subgoal(parent, 0).unwrap();
    goals.start(child).unwrap();
    goals.fail(parent).unwrap();

    goals.complete(child).unwrap();
    assert_eq!(goals.get(child).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(child).unwrap().progress, 100);
    assert_eq!(goals.get(parent).unwrap().state, GoalState::Failed);
}

/// B1: nested descendants stay independent after an ancestor fails.
#[test]
fn nested_descendants_independent_after_ancestor_failure() {
    let mut goals = GoalManager::<4>::new();
    let root = goals.create_goal(0).unwrap();
    let child = goals.add_subgoal(root, 0).unwrap();
    let grandchild = goals.add_subgoal(child, 0).unwrap();
    goals.start(grandchild).unwrap();
    goals.fail(root).unwrap();

    assert_eq!(goals.get(root).unwrap().state, GoalState::Failed);
    assert_eq!(goals.get(child).unwrap().state, GoalState::Pending);
    assert_eq!(goals.get(grandchild).unwrap().state, GoalState::Active);

    // Descendants continue their own permitted lifecycle.
    goals.complete(grandchild).unwrap();
    goals.complete(child).unwrap();
    assert_eq!(goals.get(child).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(grandchild).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(root).unwrap().state, GoalState::Failed);
}

/// C1 + terminal immutability: a Failed parent rejects prohibited
/// terminal-state mutations, and Done/Failed stay immutable.
#[test]
fn failed_parent_rejects_terminal_mutations() {
    let mut goals = GoalManager::<4>::new();
    let parent = goals.create_goal(0).unwrap();
    let child = goals.add_subgoal(parent, 0).unwrap();
    goals.fail(parent).unwrap();
    goals.complete(child).unwrap();

    assert_eq!(goals.start(parent).unwrap_err(), TarError::InvalidInput);
    assert_eq!(goals.complete(parent).unwrap_err(), TarError::InvalidInput);
    assert_eq!(goals.fail(parent).unwrap_err(), TarError::InvalidInput);
    assert_eq!(
        goals.set_progress(parent, 50).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        goals.set_priority(parent, 9).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        goals.add_subgoal(parent, 0).unwrap_err(),
        TarError::InvalidInput
    );

    // Done is immutable too.
    assert_eq!(goals.start(child).unwrap_err(), TarError::InvalidInput);
    assert_eq!(goals.fail(child).unwrap_err(), TarError::InvalidInput);
    assert_eq!(
        goals.set_progress(child, 10).unwrap_err(),
        TarError::InvalidInput
    );
}

/// Contract 7: parent completion accepts terminal children, including
/// Failed children, while a non-terminal child still blocks it.
#[test]
fn parent_completion_accepts_failed_children() {
    let mut goals = GoalManager::<4>::new();
    let parent = goals.create_goal(0).unwrap();
    let failed_child = goals.add_subgoal(parent, 0).unwrap();
    let done_child = goals.add_subgoal(parent, 0).unwrap();
    let pending_child = goals.add_subgoal(parent, 0).unwrap();

    goals.fail(failed_child).unwrap();
    goals.complete(done_child).unwrap();
    assert_eq!(goals.complete(parent).unwrap_err(), TarError::InvalidInput);

    goals.complete(pending_child).unwrap();
    goals.complete(parent).unwrap();
    assert_eq!(goals.get(parent).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(parent).unwrap().progress, 100);
    assert_eq!(goals.get(failed_child).unwrap().state, GoalState::Failed);
    assert_eq!(goals.get(done_child).unwrap().state, GoalState::Done);
}

/// Contract 8: `add_subgoal` rejects a Done parent (terminal), just as it
/// rejects a Failed parent. Done and Failed are both terminal.
#[test]
fn add_subgoal_rejects_done_parent() {
    let mut goals = GoalManager::<3>::new();
    let parent = goals.create_goal(0).unwrap();
    goals.complete(parent).unwrap();
    assert_eq!(goals.get(parent).unwrap().state, GoalState::Done);

    assert_eq!(
        goals.add_subgoal(parent, 0).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(goals.next_ready(), None);
}

/// Contract 9: `next_ready` stays deterministic (priority descending,
/// then smallest GoalId) after ancestor failure.
#[test]
fn next_ready_deterministic_after_ancestor_failure() {
    let mut goals = GoalManager::<8>::new();
    let failed = goals.create_goal(9).unwrap();
    let high = goals.add_subgoal(failed, 9).unwrap();
    let low = goals.add_subgoal(failed, 1).unwrap();
    let tie_a = goals.create_goal(5).unwrap();
    let tie_b = goals.create_goal(5).unwrap();
    goals.fail(failed).unwrap();

    // `high` is eligible even though its parent failed, and stays eligible
    // while Active with no non-terminal child (spec: non-terminal goal without
    // non-terminal children). Block it with a pending child to exercise the
    // priority/tie-break ordering among the remaining eligible goals.
    assert_eq!(goals.next_ready(), Some(high));
    goals.start(high).unwrap();
    let blocker = goals.add_subgoal(high, 0).unwrap();
    assert_eq!(goals.next_ready(), Some(tie_a));
    goals.complete(tie_a).unwrap();
    assert_eq!(goals.next_ready(), Some(tie_b));
    goals.complete(tie_b).unwrap();
    assert_eq!(goals.next_ready(), Some(low));
    goals.complete(low).unwrap();
    assert_eq!(goals.next_ready(), Some(blocker));
    goals.complete(blocker).unwrap();
    goals.complete(high).unwrap();
    assert_eq!(goals.next_ready(), None);

    // Failed ancestor is terminal and never selected.
    assert_ne!(goals.next_ready(), Some(failed));
    assert_eq!(goals.get(failed).unwrap().state, GoalState::Failed);
}

/// Contract invariants: progress bounds and acyclic parent-child
/// construction hold while a parent is failed.
#[test]
fn invariants_hold_under_failed_parent() {
    let mut goals = GoalManager::<5>::new();
    let parent = goals.create_goal(3).unwrap();
    let child = goals.add_subgoal(parent, 2).unwrap();
    let grandchild = goals.add_subgoal(child, 1).unwrap();
    goals.fail(parent).unwrap();

    assert_eq!(
        goals.set_progress(child, 101).unwrap_err(),
        TarError::InvalidInput
    );
    goals.set_progress(child, 100).unwrap();
    assert_eq!(goals.get(child).unwrap().progress, 100);
    assert_eq!(goals.get(child).unwrap().parent, Some(parent));
    assert_eq!(goals.get(grandchild).unwrap().parent, Some(child));
    assert_eq!(goals.get(parent).unwrap().parent, None);
}
