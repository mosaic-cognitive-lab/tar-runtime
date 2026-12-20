use tar_control::tgm::{GoalId, GoalManager, GoalState};
use tar_core::TarError;

#[test]
fn create_and_get_goals() {
    let mut goals = GoalManager::<2>::new();
    let root = goals.create_goal(5).unwrap();
    assert_eq!(root, GoalId(1));
    let child = goals.add_subgoal(root, 9).unwrap();
    assert_eq!(child, GoalId(2));
    assert_eq!(goals.get(root).unwrap().parent, None);
    assert_eq!(goals.get(child).unwrap().parent, Some(root));
    assert_eq!(
        goals.create_goal(1).unwrap_err(),
        TarError::CapacityExceeded
    );
    assert_eq!(goals.get(GoalId(9)), None);
}

#[test]
fn next_ready_prefers_priority_then_lowest_id() {
    let mut goals = GoalManager::<8>::new();
    let a = goals.create_goal(1).unwrap();
    let b = goals.create_goal(5).unwrap();
    let c = goals.create_goal(5).unwrap();
    assert_eq!(goals.next_ready(), Some(b));
    let child = goals.add_subgoal(b, 2).unwrap();
    assert_eq!(goals.next_ready(), Some(c));
    goals.complete(child).unwrap();
    assert_eq!(goals.next_ready(), Some(b));
    goals.fail(a).unwrap();
    goals.complete(b).unwrap();
    assert_eq!(goals.next_ready(), Some(c));
}

#[test]
fn set_priority_reorders_next_ready() {
    let mut goals = GoalManager::<2>::new();
    let a = goals.create_goal(1).unwrap();
    let b = goals.create_goal(2).unwrap();
    assert_eq!(goals.next_ready(), Some(b));
    goals.set_priority(a, 3).unwrap();
    assert_eq!(goals.next_ready(), Some(a));
}

#[test]
fn complete_rejected_while_child_active() {
    let mut goals = GoalManager::<2>::new();
    let root = goals.create_goal(0).unwrap();
    let child = goals.add_subgoal(root, 0).unwrap();
    assert_eq!(goals.complete(root).unwrap_err(), TarError::InvalidInput);
    goals.fail(child).unwrap();
    goals.complete(root).unwrap();
    assert_eq!(goals.get(root).unwrap().state, GoalState::Done);
    assert_eq!(goals.get(root).unwrap().progress, 100);
}

#[test]
fn progress_bounds_and_terminal_rejection() {
    let mut goals = GoalManager::<1>::new();
    let goal = goals.create_goal(0).unwrap();
    goals.start(goal).unwrap();
    assert_eq!(goals.get(goal).unwrap().state, GoalState::Active);
    goals.set_progress(goal, 100).unwrap();
    assert_eq!(
        goals.set_progress(goal, 101).unwrap_err(),
        TarError::InvalidInput
    );
    goals.complete(goal).unwrap();
    assert_eq!(
        goals.set_progress(goal, 10).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(goals.start(goal).unwrap_err(), TarError::InvalidInput);
    assert_eq!(
        goals.set_priority(goal, 3).unwrap_err(),
        TarError::InvalidInput
    );
    assert_eq!(goals.fail(goal).unwrap_err(), TarError::InvalidInput);
}

#[test]
fn add_subgoal_requires_existing_nonterminal_parent() {
    let mut goals = GoalManager::<2>::new();
    assert_eq!(
        goals.add_subgoal(GoalId(1), 0).unwrap_err(),
        TarError::NotFound
    );
    let root = goals.create_goal(0).unwrap();
    goals.fail(root).unwrap();
    assert_eq!(
        goals.add_subgoal(root, 0).unwrap_err(),
        TarError::InvalidInput
    );
}

#[test]
fn unknown_ids_and_zero_capacity() {
    let mut zero = GoalManager::<0>::new();
    assert_eq!(zero.create_goal(0).unwrap_err(), TarError::CapacityExceeded);
    assert_eq!(zero.next_ready(), None);

    let mut goals = GoalManager::<1>::new();
    assert_eq!(goals.start(GoalId(1)).unwrap_err(), TarError::NotFound);
    assert_eq!(
        goals.set_progress(GoalId(1), 0).unwrap_err(),
        TarError::NotFound
    );
    assert_eq!(goals.complete(GoalId(1)).unwrap_err(), TarError::NotFound);
}
