//! A comment posted from a task to its issue: what each side then holds, that
//! no round brings it back, and that nothing else is ever posted.

use super::world::{quiet_world, sync_world, two_way_world, SyncWorld, STRANGER};
use crate::hub::tests::memory::{BOT, ME};
use crate::hub::CloseAs;
use crate::issue_sync::IssueSync;
use crate::mentions::Commenter;
use crate::services::hub_issue_comments::HubCommentMap;
use crate::services::HubIssueCommentService;
use hulahoop_core::AuthorType;
use uuid::Uuid;

pub(super) const ANSWER: &str = "Fixed, thanks @octocat.";

impl SyncWorld {
    /// The task of hub issue 8, which a stranger filed.
    pub(super) async fn reported(&self) -> Uuid {
        self.came_in(8, "It wobbles", STRANGER).await
    }

    /// The owner posts a comment from the task; answers its id.
    async fn post(&self, task: Uuid, body: &str) -> Uuid {
        let by = Commenter::Person(Some(self.user().await));
        let engine = &self.base.engine;
        engine.post_comment(task, by, body).await.unwrap()
    }

    /// What the hub holds for a text the owner posted.
    pub(super) async fn signed(&self, body: &str) -> String {
        let user = self.user().await.to_string();
        let engine = &self.base.engine;
        let name = engine.author_name("human", Some(&user)).await.unwrap();
        format!("{body}\n\n— {name}, via Hulahoop")
    }

    /// Who wrote each comment on a hub issue, and what it says.
    pub(super) fn heard(&self, number: i64) -> Vec<(String, String)> {
        let comments = self.hub().issue_comments(number).into_iter();
        comments
            .map(|comment| (comment.author.login, comment.body))
            .collect()
    }

    async fn tie(&self, comment: Uuid) -> Option<HubCommentMap> {
        HubIssueCommentService::new(&self.base.engine.db)
            .of_comments(&[comment])
            .await
            .unwrap()
            .remove(&comment)
    }

    async fn can_post(&self, task: Uuid) -> bool {
        self.base.engine.can_post_to_hub(task).await.unwrap()
    }
}

/// A comment by `author`, as [`SyncWorld::said`] and [`SyncWorld::heard`] give it.
pub(super) fn by(author: &str, body: &str) -> (String, String) {
    (author.into(), body.into())
}

#[tokio::test]
async fn a_task_with_an_issue_can_post_while_its_repository_syncs() {
    let w = sync_world().await;
    let task = w.reported().await;
    let plain = w.write_task("No issue", "", None).await.id;
    for (mode, can) in [
        (IssueSync::Inbound, true),
        (IssueSync::TwoWay, true),
        (IssueSync::Off, false),
    ] {
        w.set(mode).await;
        assert_eq!(w.can_post(task).await, can, "{mode:?}");
        assert!(!w.can_post(plain).await, "{mode:?}");
    }
}

/// The permission is asked for when something is posted, not before.
#[tokio::test]
async fn whether_a_task_can_post_is_answered_without_the_hub() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.hub().deny_issue_writes();
    let before = w.hub().calls();
    assert!(w.can_post(task).await);
    assert_eq!(w.hub().calls(), before);
}

#[tokio::test]
async fn a_posted_comment_is_once_on_each_side() {
    for mode in [IssueSync::Inbound, IssueSync::TwoWay] {
        let w = sync_world().await;
        w.set(mode).await;
        let task = w.reported().await;
        let id = w.post(task, &format!("  {ANSWER}\n")).await;

        let heard = [by(BOT, &w.signed(ANSWER).await)];
        let said = [by("human", ANSWER)];
        for rounds in 0..3 {
            assert_eq!(w.heard(8), heard, "after {rounds} rounds, {mode:?}");
            assert_eq!(w.said(task).await, said, "after {rounds} rounds, {mode:?}");
            w.round().await;
        }
        assert_eq!(w.problem().await, None);

        let comment = w.comments(task).await.remove(0);
        assert_eq!(comment.id, id);
        assert_eq!(comment.author_id, Some(w.user().await.to_string()));
        let tie = w.tie(id).await.expect("it is tied to its hub comment");
        assert!(tie.posted());
        assert_eq!(tie.from_outside(), None);
        assert_eq!((tie.issue_id, tie.repo_id), (task, w.base.repo));
        assert_eq!(tie.hub_ref, w.hub().issue_comments(8)[0].id);
        assert_eq!(tie.created_by, "hulahoop");
        assert_eq!(tie.author_login, BOT);
    }
}

#[tokio::test]
async fn a_comment_on_a_published_task_is_posted_too() {
    let w = two_way_world().await;
    let task = w.planned_task("Ours", "").await.id;
    w.round().await;
    let number = w.link_of(task).await.expect("it was published").number;
    w.post(task, ANSWER).await;
    w.round().await;
    assert_eq!(w.heard(number), [by(BOT, &w.signed(ANSWER).await)]);
    assert_eq!(w.said(task).await, [by("human", ANSWER)]);
}

#[tokio::test]
async fn a_hub_comment_comes_in_beside_a_posted_one() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.hub().comment_on_issue(8, "Any news?", STRANGER);
    let posted = w.post(task, ANSWER).await;
    w.hub().comment_on_issue(8, "Thank you.", STRANGER);
    w.round().await;
    w.round().await;

    let mut said = w.said(task).await;
    said.sort();
    let expected = [
        by("hub", "Any news?"),
        by("hub", "Thank you."),
        by("human", ANSWER),
    ];
    assert_eq!(said, expected);
    for comment in w.comments(task).await {
        let tie = w.tie(comment.id).await.expect("each is on the hub");
        assert_eq!(tie.posted(), comment.id == posted, "{}", comment.body);
        let outside = (comment.id != posted).then_some(STRANGER);
        assert_eq!(tie.from_outside(), outside, "{}", comment.body);
    }
}

#[tokio::test]
async fn a_comment_written_any_other_way_stays_here() {
    let w = two_way_world().await;
    let task = w.reported().await;
    let engine = &w.base.engine;
    let user = w.user().await;
    let developer = w.base.developer.to_string();
    let person = engine.human_comment(task, Some(user), "Between us.").await;
    engine.lumi_comment(task, "Lumi's note.").await.unwrap();
    engine
        .comment(task, AuthorType::Server, None, "A notice.", false)
        .await
        .unwrap();
    engine
        .comment_on_run(
            task,
            AuthorType::Agent,
            Some(&developer),
            "What I did.",
            false,
            None,
        )
        .await
        .unwrap();
    w.round().await;
    w.round().await;

    assert_eq!(w.heard(8), []);
    assert_eq!(w.writes(), [""; 0]);
    assert_eq!(w.said(task).await.len(), 4, "nothing was doubled");
    assert_eq!(w.tie(person.unwrap()).await, None);
}

#[tokio::test]
async fn a_duplicate_is_answered_and_then_closed() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.post(task, "duplicate of #45").await;
    w.abandon(task).await;
    w.round().await;
    w.round().await;
    assert_eq!(w.hub().closed_as(8), Some(CloseAs::NotPlanned));
    let heard = [by(BOT, &w.signed("duplicate of #45").await)];
    assert_eq!(w.heard(8), heard, "why it was abandoned stays here");
    assert_eq!(w.writes(), ["comment_on_issue", "change_issue"]);
}

#[tokio::test]
async fn a_closed_issue_of_a_finished_task_is_still_answered() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.abandon(task).await;
    w.round().await;
    assert_eq!(w.hub().issue(8).state, "closed");
    w.post(task, ANSWER).await;
    assert_eq!(w.heard(8), [by(BOT, &w.signed(ANSWER).await)]);
}

#[tokio::test]
async fn lumis_comment_is_signed_by_lumi() {
    let w = sync_world().await;
    let task = w.reported().await;
    let lumi = Commenter::Lumi {
        acts_for: w.user().await,
    };
    let posted = w.base.engine.post_comment(task, lumi, ANSWER).await;
    w.round().await;
    let signed = format!("{ANSWER}\n\n— Lumi, via Hulahoop");
    assert_eq!(w.heard(8), [by(BOT, &signed)]);
    let comments = w.comments(task).await;
    assert_eq!(comments.len(), 1);
    let comment = &comments[0];
    assert_eq!(comment.id, posted.unwrap());
    assert_eq!(comment.author_type, "server");
    assert_eq!(comment.author_id.as_deref(), Some("lumi"));
}

/// The note that explains the mention is the server's, and stays here.
#[tokio::test]
async fn a_mention_in_a_posted_comment_is_acted_on() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", ME).await;
    let body = "@Developer has this.";
    w.post(task, body).await;
    w.round().await;
    let said = w.said(task).await;
    assert_eq!(said[0], by("human", body));
    assert!(said[1..].iter().any(|(author, _)| author == "server"));
    assert_eq!(w.heard(8), [by(BOT, &w.signed(body).await)]);
}

/// The link names the repository; the task may have another by now, or none.
#[tokio::test]
async fn the_repository_of_the_link_decides() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.execute("update issues set repo_id = null where title = 'It wobbles'")
        .await;
    assert!(w.can_post(task).await);
    w.post(task, ANSWER).await;
    assert_eq!(w.heard(8).len(), 1);
}

#[tokio::test]
async fn a_repository_no_mode_was_chosen_for_posts_nothing() {
    let w = quiet_world().await;
    assert!(!w.can_post(w.base.issue).await);
}
