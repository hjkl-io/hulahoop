//! Which hub comments follow their issue in, and that they start nothing.

use super::world::{quiet_world, sync_world, STRANGER};
use crate::hub::tests::memory::ME;
use crate::issue_sync::IssueSync;
use crate::services::HubIssueCommentService;

#[tokio::test]
async fn a_comment_on_a_linked_issue_appears_once() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    let issue = w.link(8).await.issue_id;
    let first = w.hub().comment_on_issue(8, "Mine too.", STRANGER);
    w.round().await;
    w.round().await;
    let second = w.hub().comment_on_issue(8, "Looking.", ME);
    w.round().await;
    w.round().await;

    let comments = w.comments(issue).await;
    let ids: Vec<_> = comments.iter().map(|comment| comment.id).collect();
    let ties = HubIssueCommentService::new(&w.base.engine.db)
        .of_comments(&ids)
        .await
        .unwrap();
    let expected = [
        ("Mine too.", STRANGER, first, true),
        ("Looking.", ME, second, false),
    ];
    assert_eq!(comments.len(), expected.len());
    for (comment, (body, login, hub_ref, outside)) in comments.iter().zip(expected) {
        assert_eq!(comment.body, body);
        assert_eq!(comment.author_type, "hub");
        assert_eq!(comment.author_id.as_deref(), Some(login));
        assert!(!comment.pinned);
        let tie = &ties[&comment.id];
        assert_eq!(tie.hub_ref, hub_ref);
        assert_eq!((tie.issue_id, tie.repo_id), (issue, w.base.repo));
        assert_eq!(tie.created_by, "hub");
        assert_eq!(tie.author_login, login);
        assert_eq!(tie.outside, outside, "{login}");
    }
}

#[tokio::test]
async fn comments_on_pull_requests_and_unlinked_issues_appear_nowhere() {
    let w = quiet_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.set(IssueSync::Inbound).await;
    w.hub().open(7, "f00d", STRANGER);
    w.hub().comment_on_pull(7, "On the pull.", STRANGER);
    w.hub().comment_on_issue(8, "On the old one.", STRANGER);
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.hub().comment_on_issue(9, "On the new one.", STRANGER);
    w.round().await;

    let stored: Vec<String> =
        sqlx::query_scalar("select body from comments where author_type = 'hub'")
            .fetch_all(&w.base.engine.db.pool)
            .await
            .unwrap();
    assert_eq!(stored, ["On the new one."]);
}

#[tokio::test]
async fn a_comment_naming_an_agent_starts_nothing() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, ME);
    w.round().await;
    let issue = w.link(8).await.issue_id;
    let body = "@Developer please fix this. @Lumi too.";
    w.hub().comment_on_issue(8, body, ME);
    w.round().await;

    let heard = [("hub".to_string(), body.to_string())];
    assert_eq!(w.said(issue).await, heard);
    assert_eq!(w.runs(issue).await, 0);
    assert_eq!(w.task(issue).await.status, "backlog");

    // The same words from a person are heard, so the silence is the hub's.
    let user = w.user().await;
    w.base
        .engine
        .human_comment(issue, Some(user), "@Developer please fix this.")
        .await
        .unwrap();
    let said = w.said(issue).await;
    assert!(
        said.iter().any(|(author, _)| author == "server"),
        "{said:?}"
    );
}

/// The comment and its tie are one write.
#[tokio::test]
async fn a_comment_that_cannot_be_stored_is_tried_again() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    let issue = w.link(8).await.issue_id;
    w.execute("create trigger full before insert on hub_issue_comments begin select raise(abort, 'no room'); end").await;
    w.hub().comment_on_issue(8, "Mine too.", STRANGER);
    w.round().await;
    assert_eq!(w.said(issue).await, [], "no comment without its tie");
    assert!(w.problem().await.is_some(), "the failure is shown");

    w.execute("drop trigger full").await;
    w.round().await;
    assert_eq!(
        w.said(issue).await,
        [("hub".to_string(), "Mine too.".to_string())]
    );
    assert_eq!(w.problem().await, None);
}
