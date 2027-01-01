//! A workspace with one onboarded repository and one agent that may start
//! there, and tasks in it that came from outside or did not.

use crate::db::{now_rfc3339, Db};
use crate::engine::Engine;
use crate::model::{Issue, Run};
use crate::services::hub_issues::{HubIssueService, NewLink, BY_HUB};
use crate::services::tests::rows::{repository, task};
use crate::services::{IssueLinkService, IssueService, MilestoneService, RunService};
use crate::waits::Asked;
use anyhow::Result;
use hulahoop_core::IssueStatus;
use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs};
use uuid::Uuid;

/// People work every status, so a move starts nothing by itself.
const BY_PEOPLE: &str = "# Workflows\n\nTurns: 6\n\n## Backlog\n\nUsers: human\n\nNext: To do\n\n## To do\n\nUsers: human\n\nNext: In progress\n\nNext: Backlog\n\n## In progress\n\nUsers: human\n\nNext: In review\n\n## Blocked\n\nUsers: human\n\nNext: In progress\n\n## In review\n\nUsers: human\n\nNext: Done\n\n## Done\n\nUsers: human\n\nNext: none\n";

pub(crate) struct World {
    pub(crate) engine: Arc<Engine>,
    pub(crate) workspace: Uuid,
    pub(crate) repo: Uuid,
    /// An agent with a passed preflight on `repo`.
    pub(crate) developer: Uuid,
    /// The workspace's owner.
    pub(crate) user: Uuid,
    directory: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

pub(crate) async fn world(tag: &str) -> World {
    let directory = env::temp_dir().join(format!("hulahoop-outside-{tag}-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    let workspace = db.seed_local().await.unwrap();
    let user = db.local_user_id().await.unwrap();
    let repo = repository(&db, workspace).await;
    let developer = Uuid::now_v7();
    let now = now_rfc3339();
    sqlx::query("update repos set onboarded_at = ? where id = ?")
        .bind(&now)
        .bind(repo)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("insert into agents (id, workspace_id, name, adapter, model, created_at, updated_at) values (?,?,'Developer','pi','model-x',?,?)")
        .bind(developer).bind(workspace).bind(&now).bind(&now)
        .execute(&db.pool).await.unwrap();
    sqlx::query("insert into agent_preflight (agent_id, repo_id, ok, detail, checked_at) values (?,?,1,'ok',?)")
        .bind(developer).bind(repo).bind(&now)
        .execute(&db.pool).await.unwrap();
    let engine = Arc::new(Engine::new(db));
    engine.set_workflow(workspace, BY_PEOPLE).await.unwrap();
    World {
        engine,
        workspace,
        repo,
        developer,
        user,
        directory,
    }
}

/// The hub issue the task `HUB-{number}` is tied to: never the same number,
/// so a sentence that mixes the two up is caught.
fn hub_number(number: i64) -> i64 {
    800 + number
}

/// Why nothing but a person may act on the task `HUB-{number}`.
pub(crate) fn reason(number: i64) -> String {
    format!(
        "`HUB-{number}` came from GitHub issue #{}, filed by @octocat, who is not in this workspace. A person has to start it, move it out of Backlog or give it a milestone first.",
        hub_number(number)
    )
}

/// What a refused call said.
pub(crate) fn refusal<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("the call was not refused"),
        Err(error) => format!("{error:#}"),
    }
}

impl World {
    /// The Backlog task `HUB-{number}`, which is no hub issue.
    pub(crate) async fn plain(&self, number: i64) -> Uuid {
        task(&self.engine.db, self.workspace, self.repo, number).await
    }

    /// Ties `issue`, the task `HUB-{number}`, to an issue `octocat` filed.
    pub(crate) async fn link(&self, issue: Uuid, number: i64, outside: bool) {
        let link = NewLink {
            issue_id: issue,
            repo_id: self.repo,
            number: hub_number(number),
            url: "https://github.com/acme/widgets/issues/1",
            created_by: BY_HUB,
            author_login: "octocat",
            outside,
            state: "open",
            text_seen: "aa01",
            hub_updated_at: None,
            milestone_number: None,
        };
        HubIssueService::link_in(&self.engine.db.orm, link)
            .await
            .unwrap();
    }

    /// The Backlog task `HUB-{number}` from outside, which nobody accepted.
    pub(crate) async fn outside(&self, number: i64) -> Uuid {
        let issue = self.plain(number).await;
        self.link(issue, number, true).await;
        issue
    }

    /// `HUB-{number}` from outside, whose one run failed and left it in
    /// Backlog.
    pub(crate) async fn outside_with_failed_run(&self, number: i64) -> Uuid {
        let issue = self.plain(number).await;
        let run = self
            .engine
            .start_run(issue, Some(self.developer), None)
            .await
            .unwrap();
        RunService::new(&self.engine.db)
            .end_without_report(run.id, "failed", "the host went away", None, None)
            .await
            .unwrap();
        self.link(issue, number, true).await;
        issue
    }

    /// Makes `subs` the sub-tasks of `parent`, in this order.
    pub(crate) async fn family(&self, parent: Uuid, subs: &[Uuid]) {
        for sub in subs {
            IssueLinkService::new(&self.engine.db)
                .place_under(*sub, parent, &now_rfc3339())
                .await
                .unwrap();
        }
    }

    /// Writes the status as it is stored, past every rule.
    pub(crate) async fn put_in(&self, issue: Uuid, status: IssueStatus) {
        IssueService::new(&self.engine.db)
            .set_status(issue, status.as_str(), None, &now_rfc3339())
            .await
            .unwrap();
    }

    pub(crate) async fn milestone(&self) -> Uuid {
        MilestoneService::new(&self.engine.db)
            .create(self.workspace, None, "Spring".into(), String::new(), None)
            .await
            .unwrap()
            .id
    }

    pub(crate) async fn stored(&self, issue: Uuid) -> Issue {
        IssueService::new(&self.engine.db).get(issue).await.unwrap()
    }

    pub(crate) async fn status(&self, issue: Uuid) -> String {
        self.stored(issue).await.status
    }

    pub(crate) async fn runs(&self, issue: Uuid) -> i64 {
        sqlx::query_scalar("select count(*) from runs where issue_id = ?")
            .bind(issue)
            .fetch_one(&self.engine.db.pool)
            .await
            .unwrap()
    }

    pub(crate) async fn comments(&self, issue: Uuid) -> i64 {
        sqlx::query_scalar("select count(*) from comments where issue_id = ?")
            .bind(issue)
            .fetch_one(&self.engine.db.pool)
            .await
            .unwrap()
    }

    /// Whether the task still waits for a person.
    pub(crate) async fn awaits(&self, issue: Uuid) -> bool {
        HubIssueService::new(&self.engine.db)
            .awaiting(issue)
            .await
            .unwrap()
            .is_some()
    }

    /// A start of the Developer on the task, asked for by `asked`.
    pub(crate) async fn start(&self, issue: Uuid, asked: Asked) -> Result<Run> {
        self.engine
            .start_run_spending(issue, Some(self.developer), None, false, asked, None)
            .await
    }

    /// The workspace's owner accepted `HUB-{number}`, so the server's own
    /// start is no longer refused for where the task came from. It may be
    /// refused for another reason, such as a run that is already there.
    pub(crate) async fn assert_accepted(&self, issue: Uuid, number: i64, by: &str) {
        let link = HubIssueService::new(&self.engine.db)
            .of_issue(issue)
            .await
            .unwrap()
            .unwrap();
        assert!(link.accepted_at.is_some(), "{by} accepts the task");
        assert_eq!(link.accepted_by, Some(self.user), "{by} records who");
        if let Err(error) = self.start(issue, Asked::Server).await {
            assert_ne!(format!("{error:#}"), reason(number), "{by}");
        }
    }
}
