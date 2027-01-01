//! A hub-owned description is refused to people's edits only: a tick an agent
//! makes in its checklist is still written into it.

use crate::decisions::tests::stage;
use crate::services::issues::TextField;
use crate::services::tests::rows::hub_link;
use crate::services::{IssueService, RunService};

#[tokio::test]
async fn a_checklist_tick_is_written_into_a_description_the_hub_owns() {
    let stage = stage("hub-owned-tick").await;
    let engine = &stage.engine;
    let issues = IssueService::new(&engine.db);
    issues
        .set_text(stage.issue, TextField::Body, "- [ ] It works\n- [ ] Docs\n")
        .await
        .unwrap();
    let issue = issues.get(stage.issue).await.unwrap();
    let repo = issue.repo_id.expect("the stage's task has a repository");
    hub_link(&engine.db, stage.issue, repo, 812, "hub", false).await;

    let run = RunService::new(&engine.db).get(stage.run).await.unwrap();
    engine
        .record_check(&run, &issue, "task", 1, true)
        .await
        .unwrap();
    engine.apply_checks(&issue, &run).await.unwrap();
    assert_eq!(
        issues.get(stage.issue).await.unwrap().body,
        "- [x] It works\n- [ ] Docs\n"
    );
}
