//! What the hub's conflict answer becomes in the pull request cache: a
//! listing that never asked stores nothing, a pending answer is unknown.

use super::*;
use crate::hub::ConflictCheck;

#[test]
fn a_hub_conflict_answer_maps_to_the_cached_state() {
    assert_eq!(MergeableState::from_hub(ConflictCheck::NotAsked), None);
    assert_eq!(
        MergeableState::from_hub(ConflictCheck::Pending),
        Some(MergeableState::Unknown)
    );
    assert_eq!(
        MergeableState::from_hub(ConflictCheck::Clean),
        Some(MergeableState::Clean)
    );
    assert_eq!(
        MergeableState::from_hub(ConflictCheck::Conflicting),
        Some(MergeableState::Conflicting)
    );
}
