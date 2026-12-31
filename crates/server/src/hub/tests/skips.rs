//! What only some hubs can do is skipped on a hub that cannot, and nothing is
//! asked of it on the way.

use super::bare::bare_world;

#[tokio::test]
async fn a_hub_that_asks_nobody_for_a_review_is_sent_nothing() {
    let world = bare_world().await;

    world
        .engine
        .ask_for_review_again(world.repo, 1)
        .await
        .unwrap();

    world.hub.assert_opened();
    assert!(world.hub.calls().is_empty(), "{:?}", world.hub.calls());
}

#[tokio::test]
async fn a_failing_check_is_listed_without_notes_when_the_hub_keeps_none() {
    let world = bare_world().await;

    let feedback = world
        .engine
        .pull_request_feedback(world.repo, 1)
        .await
        .unwrap()
        .expect("the failing check is something to fix");

    world.hub.assert_opened();
    assert_eq!(feedback.number, 1);
    assert_eq!(feedback.head_sha, "sha1");
    assert!(feedback.comments.is_empty());
    let [check] = feedback.checks.as_slice() else {
        panic!("one check failed: {:?}", feedback.checks);
    };
    assert_eq!(check.name, "lint");
    assert_eq!(check.conclusion, "failure");
    assert!(check.annotations.is_empty(), "{:?}", check.annotations);
    assert_eq!(world.hub.calls(), ["pull", "checks", "unresolved_comments"]);
}
