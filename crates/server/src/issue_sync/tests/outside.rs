//! Whether an issue's author is somebody in the workspace, and that the
//! server starts nothing on a task of anybody else.

use super::world::{sync_world, STRANGER};
use crate::hub::tests::memory::ME;

/// The Developer works Backlog.
const BY_AGENT: &str = "# Workflows\n\nTurns: 6\n\n## Backlog\n\nUsers: @Developer\n\nNext: To do\n\n## To do\n\nUsers: @Developer\n\nNext: In progress\n\n## In progress\n\nUsers: human\n\nNext: In review\n\n## Blocked\n\nUsers: human\n\nNext: In progress\n\n## In review\n\nUsers: human\n\nNext: Done\n\n## Done\n\nUsers: human\n\nNext: none\n";

#[tokio::test]
async fn only_a_members_issue_may_be_dispatched_by_the_server() {
    let w = sync_world().await;
    let engine = &w.base.engine;
    engine.set_workflow(w.workspace, BY_AGENT).await.unwrap();
    w.hub().file_issue(8, "From a member", None, ME);
    w.hub().file_issue(9, "From a stranger", None, STRANGER);
    w.round().await;

    for (number, outside) in [(8, false), (9, true)] {
        let link = w.link(number).await;
        assert_eq!(link.outside, outside, "#{number}");
        assert_eq!(link.awaiting_acceptance(), outside, "#{number}");
        let task = w.task(link.issue_id).await;
        engine.dispatch_if_agent_owns(&task).await.unwrap();
        let started = w.runs(task.id).await > 0;
        assert_eq!(started, !outside, "#{number}");
    }
}
