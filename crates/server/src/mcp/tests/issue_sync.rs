//! `set_issue_sync` is Lumi's only when a person asks in the conversation, and
//! its Undo puts back the mode that was stored before it.

use crate::decisions::tests::{stage, Stage};
use crate::mcp::effects::ASKED_ONLY;
use crate::mcp::lumi_caller::{LumiAsk, Origin};
use crate::mcp::tools::{self, Kind};
use crate::mcp::{run_call, Caller, Touched};
use crate::services::IssueService;
use anyhow::Result;
use serde_json::{json, Value};
use uuid::Uuid;

/// A stage whose task's repository is on GitHub, and that repository.
async fn on_github(tag: &str) -> (Stage, Uuid) {
    let stage = stage(tag).await;
    let db = &stage.engine.db;
    let task = IssueService::new(db).get(stage.issue).await.unwrap();
    let repo = task.repo_id.expect("the stage's task has a repository");
    sqlx::query("update repos set name = 'widgets', remote_url = 'https://github.com/acme/widgets.git' where id = ?")
        .bind(repo)
        .execute(&db.pool)
        .await
        .unwrap();
    (stage, repo)
}

/// `set_issue_sync` called by Lumi for the owner, as `handle` calls it.
async fn lumi_sets(stage: &Stage, origin: Origin, arguments: &Value) -> (Result<Value>, Touched) {
    let db = &stage.engine.db;
    let caller = Caller::Lumi {
        user: db.local_user_id().await.unwrap(),
        ask: LumiAsk {
            job: Uuid::now_v7(),
            workspace: db.seed_local().await.unwrap(),
            origin,
        },
    };
    let tool = "set_issue_sync";
    let found =
        tools::find(Kind::Person, tool, false).unwrap_or_else(|| panic!("{tool} is a person tool"));
    let args = tools::validate(found, Some(arguments)).unwrap();
    let mut touched = Touched::default();
    let result = run_call(&stage.engine, &caller, tool, &args, &mut touched).await;
    (result, touched)
}

async fn stored(stage: &Stage, repo: Uuid) -> String {
    sqlx::query_scalar("select issue_sync from repos where id = ?")
        .bind(repo)
        .fetch_one(&stage.engine.db.pool)
        .await
        .expect("repos.issue_sync is stored")
}

#[tokio::test]
async fn undoing_a_set_mode_puts_back_the_one_before_it() {
    let (stage, repo) = on_github("sync-undo").await;
    for (before, after) in [("off", "inbound"), ("inbound", "off")] {
        let asked = json!({"repository": repo, "mode": after});
        let (set, touched) = lumi_sets(&stage, Origin::Conversation, &asked).await;
        assert_eq!(
            set.unwrap(),
            json!({"repository": repo, "name": "widgets", "issue_sync": after})
        );
        assert_eq!(stored(&stage, repo).await, after);
        assert!(touched.workspace.is_some(), "the call names its workspace");

        let undo = touched.undo.expect("a changed mode can be put back");
        assert_eq!(
            (undo.tool, &undo.arguments),
            (
                "set_issue_sync",
                &json!({"repository": repo, "mode": before})
            )
        );
        let (undone, _) = lumi_sets(&stage, Origin::Conversation, &undo.arguments).await;
        undone.unwrap();
        assert_eq!(stored(&stage, repo).await, before);

        lumi_sets(&stage, Origin::Conversation, &asked)
            .await
            .0
            .unwrap();
    }
}

#[tokio::test]
async fn setting_the_mode_it_has_offers_no_undo() {
    let (stage, repo) = on_github("sync-same").await;
    let asked = json!({"repository": repo, "mode": "off"});
    let (set, touched) = lumi_sets(&stage, Origin::Conversation, &asked).await;
    assert_eq!(set.unwrap()["issue_sync"], "off");
    assert!(touched.undo.is_none(), "nothing changed");
}

#[tokio::test]
async fn a_routine_may_not_set_the_mode() {
    let (stage, repo) = on_github("sync-routine").await;
    let asked = json!({"repository": repo, "mode": "inbound"});
    let (refused, _) = lumi_sets(&stage, Origin::Routine, &asked).await;
    assert_eq!(format!("{:#}", refused.unwrap_err()), ASKED_ONLY);
    assert_eq!(stored(&stage, repo).await, "off", "the mode stays");
}
