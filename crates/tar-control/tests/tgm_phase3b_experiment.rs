use tar_control::tgm::{GoalManager, GoalState};
use tar_core::TarError;

#[test]
fn parent_failure_preserves_every_child_state() {
    let mut goals = GoalManager::<5>::new();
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
}

#[test]
fn children_can_progress_after_parent_failure() {
    let mut goals = GoalManager::<3>::new();
    let parent = goals.create_goal(0).unwrap();
    let pending = goals.add_subgoal(parent, 0).unwrap();
    let active = goals.add_subgoal(parent, 0).unwrap();
    goals.start(active).unwrap();
    goals.fail(parent).unwrap();

    goals.start(pending).unwrap();
    goals.complete(active).unwrap();

    assert_eq!(goals.get(parent).unwrap().state, GoalState::Failed);
    assert_eq!(goals.get(pending).unwrap().state, GoalState::Active);
    assert_eq!(goals.get(active).unwrap().state, GoalState::Done);
}

#[test]
fn parent_completes_when_all_children_are_terminal_including_failed() {
    let mut goals = GoalManager::<3>::new();
    let parent = goals.create_goal(0).unwrap();
    let done = goals.add_subgoal(parent, 0).unwrap();
    let failed = goals.add_subgoal(parent, 0).unwrap();
    goals.complete(done).unwrap();
    goals.fail(failed).unwrap();

    goals.complete(parent).unwrap();

    assert_eq!(goals.get(parent).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(done).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(failed).unwrap().state, GoalState::Failed);
}

#[test]
fn terminal_parents_reject_new_children_and_failed_goals_reject_restart() {
    let mut goals = GoalManager::<4>::new();
    let failed_parent = goals.create_goal(0).unwrap();
    let done_parent = goals.create_goal(0).unwrap();
    let failed_child = goals.add_subgoal(failed_parent, 0).unwrap();
    goals.fail(failed_parent).unwrap();
    goals.complete(done_parent).unwrap();
    goals.fail(failed_child).unwrap();

    assert_eq!(
        goals.add_subgoal(failed_parent, 0).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        goals.add_subgoal(done_parent, 0).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(
        goals.start(failed_child).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(goals.get(failed_child).unwrap().state, GoalState::Failed);
}

#[test]
fn nested_children_keep_independent_lifecycles_after_grandparent_failure() {
    let mut goals = GoalManager::<3>::new();
    let root = goals.create_goal(1).unwrap();
    let child = goals.add_subgoal(root, 2).unwrap();
    let grandchild = goals.add_subgoal(child, 3).unwrap();

    goals.fail(root).unwrap();
    goals.start(child).unwrap();
    goals.start(grandchild).unwrap();
    goals.fail(grandchild).unwrap();
    goals.complete(child).unwrap();

    assert_eq!(goals.get(root).unwrap().state, GoalState::Failed);
    assert_eq!(goals.get(child).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(grandchild).unwrap().state, GoalState::Failed);
}

#[test]
fn next_ready_remains_deterministic_after_ancestor_failure() {
    let mut goals = GoalManager::<4>::new();
    let failed_root = goals.create_goal(9).unwrap();
    let first = goals.add_subgoal(failed_root, 5).unwrap();
    let second = goals.create_goal(5).unwrap();
    let lower_priority = goals.create_goal(4).unwrap();
    goals.fail(failed_root).unwrap();

    for _ in 0..10 {
        assert_eq!(goals.next_ready(), Some(first));
    }

    goals.start(first).unwrap();
    assert_eq!(goals.next_ready(), Some(first));
    goals.complete(first).unwrap();
    assert_eq!(goals.next_ready(), Some(second));
    assert_ne!(goals.next_ready(), Some(lower_priority));
}
