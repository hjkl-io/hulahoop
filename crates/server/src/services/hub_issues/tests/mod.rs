use super::*;
use crate::services::testing::TestDb;
use crate::services::tests::rows::{repository, task};
use crate::services::RepoService;
use std::collections::HashSet;

/// Issue 41 of `repo`, filed by `octocat` on the hub.
fn link(issue_id: Uuid, repo_id: Uuid, outside: bool) -> NewLink<'static> {
    NewLink {
        issue_id,
        repo_id,
        number: 41,
        url: "https://github.com/acme/widgets/issues/41",
        created_by: BY_HUB,
        author_login: "octocat",
        outside,
        state: "open",
        text_seen: "aa01",
        hub_updated_at: Some("2027-01-01T08:00:00Z"),
        milestone_number: None,
    }
}

#[tokio::test]
async fn a_link_is_read_back_by_task_and_by_number() {
    let (db, workspace) = TestDb::new("hub-issues-read").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let first = task(&db, workspace, repo, 1).await;
    let second = task(&db, workspace, repo, 2).await;
    let plain = task(&db, workspace, repo, 3).await;
    let links = HubIssueService::new(&db);
    HubIssueService::link_in(&db.orm, link(first, repo, true))
        .await
        .unwrap();
    let published = NewLink {
        number: 42,
        created_by: BY_HULAHOOP,
        hub_updated_at: None,
        milestone_number: Some(7),
        ..link(second, repo, false)
    };
    HubIssueService::link_in(&db.orm, published).await.unwrap();

    let read = links.of_issue(first).await.unwrap().unwrap();
    assert_eq!(
        (read.issue_id, read.repo_id, read.number),
        (first, repo, 41)
    );
    assert_eq!(read.url, "https://github.com/acme/widgets/issues/41");
    assert_eq!(
        (read.created_by.as_str(), read.author_login.as_str()),
        ("hub", "octocat")
    );
    assert!(read.outside && read.awaiting_acceptance());
    assert_eq!((read.accepted_at, read.accepted_by), (None, None));
    assert_eq!(
        (read.state.as_str(), read.text_seen.as_str()),
        ("open", "aa01")
    );
    assert_eq!(read.hub_updated_at.as_deref(), Some("2027-01-01T08:00:00Z"));
    assert!(!read.created_at.is_empty());
    assert_eq!(read.milestone_number, None);
    assert!(links.of_issue(plain).await.unwrap().is_none());

    let numbered = links.by_number(repo, 42).await.unwrap().unwrap();
    assert_eq!(numbered.issue_id, second);
    assert_eq!(numbered.created_by, "hulahoop");
    assert!(!numbered.outside && !numbered.awaiting_acceptance());
    assert_eq!(numbered.hub_updated_at, None);
    assert_eq!(numbered.milestone_number, Some(7));
    assert!(links.by_number(repo, 43).await.unwrap().is_none());
    assert!(links.by_number(other_repo, 41).await.unwrap().is_none());

    let many = links.of_issues(&[first, second, plain]).await.unwrap();
    assert_eq!(
        many.keys().copied().collect::<HashSet<_>>(),
        HashSet::from([first, second])
    );
    assert_eq!((many[&first].number, many[&second].number), (41, 42));
    assert!(links.of_issues(&[]).await.unwrap().is_empty());
}

#[tokio::test]
async fn one_hub_issue_is_one_task() {
    let (db, workspace) = TestDb::new("hub-issues-unique").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let first = task(&db, workspace, repo, 1).await;
    let second = task(&db, workspace, repo, 2).await;
    HubIssueService::link_in(&db.orm, link(first, repo, false))
        .await
        .unwrap();

    let refused = HubIssueService::link_in(&db.orm, link(second, repo, false))
        .await
        .unwrap_err();
    let said = format!("{refused:#}");
    assert!(
        said.contains("UNIQUE constraint failed: hub_issues.repo_id, hub_issues.number"),
        "{said}"
    );
    let links = HubIssueService::new(&db);
    let kept = links.by_number(repo, 41).await.unwrap().unwrap();
    assert_eq!(kept.issue_id, first);
    HubIssueService::link_in(&db.orm, link(second, other_repo, false))
        .await
        .expect("the same number in another repository is another issue");
}

#[tokio::test]
async fn what_was_last_seen_is_replaced() {
    let (db, workspace) = TestDb::new("hub-issues-seen").await;
    let repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    HubIssueService::link_in(&db.orm, link(issue, repo, true))
        .await
        .unwrap();
    let links = HubIssueService::new(&db);
    links
        .set_seen(issue, "closed", "bb02", Some("2027-01-02T08:00:00Z"))
        .await
        .unwrap();
    let read = links.of_issue(issue).await.unwrap().unwrap();
    assert_eq!(
        (read.state.as_str(), read.text_seen.as_str()),
        ("closed", "bb02")
    );
    assert_eq!(read.hub_updated_at.as_deref(), Some("2027-01-02T08:00:00Z"));
    assert!(read.awaiting_acceptance(), "the rest of the link stays");
}

#[tokio::test]
async fn an_outside_issue_is_accepted_once() {
    let (db, workspace) = TestDb::new("hub-issues-accept").await;
    let repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    HubIssueService::link_in(&db.orm, link(issue, repo, true))
        .await
        .unwrap();
    let links = HubIssueService::new(&db);
    let (owner, late) = (db.local_user_id().await.unwrap(), Uuid::now_v7());
    let waiting = links.awaiting(issue).await.unwrap().unwrap();
    assert_eq!(waiting.issue_id, issue);

    assert!(links
        .accept(issue, owner, "2027-01-01T09:00:00Z")
        .await
        .unwrap());
    assert!(links.awaiting(issue).await.unwrap().is_none());
    assert!(!links
        .accept(issue, late, "2027-01-01T10:00:00Z")
        .await
        .unwrap());
    let read = links.of_issue(issue).await.unwrap().unwrap();
    assert_eq!(read.accepted_by, Some(owner), "the first acceptance stays");
    assert_eq!(read.accepted_at.as_deref(), Some("2027-01-01T09:00:00Z"));
    assert!(read.outside && !read.awaiting_acceptance());
}

#[tokio::test]
async fn an_issue_that_is_not_from_outside_needs_no_acceptance() {
    let (db, workspace) = TestDb::new("hub-issues-inside").await;
    let repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    HubIssueService::link_in(&db.orm, link(issue, repo, false))
        .await
        .unwrap();
    let links = HubIssueService::new(&db);
    let owner = db.local_user_id().await.unwrap();
    assert!(links.awaiting(issue).await.unwrap().is_none());
    assert!(!links
        .accept(issue, owner, "2027-01-01T09:00:00Z")
        .await
        .unwrap());
    let read = links.of_issue(issue).await.unwrap().unwrap();
    assert_eq!((read.accepted_at, read.accepted_by), (None, None));
}

#[tokio::test]
async fn unlinking_the_repository_forgets_its_links_and_leaves_the_others() {
    let (db, workspace) = TestDb::new("hub-issues-cascade").await;
    let (home, repo) = (
        repository(&db, workspace).await,
        repository(&db, workspace).await,
    );
    let issue = task(&db, workspace, home, 1).await;
    HubIssueService::link_in(&db.orm, link(issue, repo, false))
        .await
        .unwrap();
    sqlx::query("delete from repos where id = ?")
        .bind(repo)
        .execute(&db.pool)
        .await
        .unwrap();
    let links = HubIssueService::new(&db);
    assert!(links.of_issue(issue).await.unwrap().is_none());
    assert!(RepoService::new(&db).find(home).await.unwrap().is_some());
}

#[tokio::test]
async fn what_was_sent_is_recorded_on_one_of_the_repositorys_links() {
    let (db, workspace) = TestDb::new("hub-issues-sent").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let links = HubIssueService::new(&db);
    let mut tasks = Vec::new();
    for (at, number, created_by, in_repo) in [
        (1, 52, BY_HULAHOOP, repo),
        (2, 51, BY_HULAHOOP, repo),
        (3, 53, BY_HUB, repo),
        (4, 51, BY_HULAHOOP, other_repo),
    ] {
        let issue = task(&db, workspace, repo, at).await;
        let new = NewLink {
            number,
            created_by,
            ..link(issue, in_repo, false)
        };
        HubIssueService::link_in(&db.orm, new).await.unwrap();
        tasks.push(issue);
    }
    let held = links.in_repo(repo).await.unwrap();
    let held: Vec<_> = held
        .iter()
        .map(|link| (link.number, link.created_by.as_str()))
        .collect();
    assert_eq!(held, [(51, BY_HULAHOOP), (52, BY_HULAHOOP), (53, BY_HUB)]);

    let before = links.of_issue(tasks[0]).await.unwrap().unwrap();
    let later = "2027-01-01T09:00:00Z";
    links.set_sent(tasks[0], "bb02", Some(later)).await.unwrap();
    links.set_sent(tasks[0], "cc03", None).await.unwrap();
    let expected = HubIssueLink {
        text_seen: "cc03".into(),
        hub_updated_at: Some(later.into()),
        ..before
    };
    assert_eq!(links.of_issue(tasks[0]).await.unwrap(), Some(expected));
    let untouched = links.of_issue(tasks[1]).await.unwrap().unwrap();
    assert_eq!(untouched.text_seen, "aa01");
}

#[tokio::test]
async fn a_close_is_recorded_and_forgotten_on_one_link() {
    let (db, workspace) = TestDb::new("hub-issues-close").await;
    let repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    let other = task(&db, workspace, repo, 2).await;
    for (task, number) in [(issue, 41), (other, 42)] {
        let new = NewLink {
            number,
            ..link(task, repo, false)
        };
        HubIssueService::link_in(&db.orm, new).await.unwrap();
    }
    let links = HubIssueService::new(&db);
    let before = links.of_issue(issue).await.unwrap().unwrap();
    let untouched = links.of_issue(other).await.unwrap();
    assert_eq!(before.close_sent_at, None);

    let (sent, later) = ("2027-01-02T09:00:00Z", "2027-01-02T09:00:01Z");
    links.set_closed(issue, sent, None).await.unwrap();
    let closed = HubIssueLink {
        state: "closed".into(),
        close_sent_at: Some(sent.into()),
        ..before
    };
    assert_eq!(links.of_issue(issue).await.unwrap().as_ref(), Some(&closed));
    links.set_closed(issue, sent, Some(later)).await.unwrap();
    let closed = HubIssueLink {
        hub_updated_at: Some(later.into()),
        ..closed
    };
    assert_eq!(links.of_issue(issue).await.unwrap().as_ref(), Some(&closed));

    links.set_close_sent(issue, None).await.unwrap();
    let reopened = HubIssueLink {
        close_sent_at: None,
        ..closed.clone()
    };
    assert_eq!(links.of_issue(issue).await.unwrap(), Some(reopened));
    links.set_close_sent(issue, Some(sent)).await.unwrap();
    assert_eq!(links.of_issue(issue).await.unwrap(), Some(closed));
    assert_eq!(links.of_issue(other).await.unwrap(), untouched);
}

#[tokio::test]
async fn the_milestone_last_attached_is_recorded_and_outlives_what_is_seen() {
    let (db, workspace) = TestDb::new("hub-issues-milestone").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    let other = task(&db, workspace, repo, 2).await;
    for (task, repo) in [(issue, repo), (other, other_repo)] {
        HubIssueService::link_in(&db.orm, link(task, repo, false))
            .await
            .unwrap();
    }
    let links = HubIssueService::new(&db);
    let before = links.of_issue(issue).await.unwrap().unwrap();
    let later = "2027-01-01T09:00:00Z";
    links
        .set_milestone(issue, Some(7), Some(later))
        .await
        .unwrap();
    let attached = HubIssueLink {
        milestone_number: Some(7),
        hub_updated_at: Some(later.into()),
        ..before
    };
    assert_eq!(
        links.of_issue(issue).await.unwrap().as_ref(),
        Some(&attached)
    );

    links
        .set_seen(issue, "open", "aa01", Some(later))
        .await
        .unwrap();
    links.set_sent(issue, "aa01", None).await.unwrap();
    assert_eq!(
        links.of_issue(issue).await.unwrap().as_ref(),
        Some(&attached)
    );

    links.set_milestone(issue, None, None).await.unwrap();
    let detached = HubIssueLink {
        milestone_number: None,
        ..attached
    };
    assert_eq!(links.of_issue(issue).await.unwrap(), Some(detached));
    let untouched = links.of_issue(other).await.unwrap().unwrap();
    assert_eq!(
        untouched.hub_updated_at.as_deref(),
        Some("2027-01-01T08:00:00Z")
    );
}
