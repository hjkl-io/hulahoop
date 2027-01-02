//! Two-way as a person chooses it, in the app and with the tool, and what the
//! app and the tools then say is on the hub.

use super::world::{quiet_world, two_way_world, SyncWorld};
use serde_json::{json, Value};
use uuid::Uuid;

/// A planned task is an issue on the memory hub after one round, and the app
/// reads its number.
async fn a_planned_task_becomes_an_issue(w: &SyncWorld) {
    let task = w.planned_task("Ours", "The text.").await;
    assert_eq!(w.writes(), [""; 0], "nothing is sent before the round");
    w.round().await;
    assert_eq!(w.writes(), ["create_issue"]);
    let hub_issue = w.read_issue(&task, "hubIssue { number createdBy }").await["hubIssue"].clone();
    assert_eq!(hub_issue["createdBy"], "hulahoop");
    let number = hub_issue["number"].as_i64().expect("the issue's number");
    let issue = w.hub().issue(number);
    assert_eq!(issue.title, "Ours");
    assert_eq!(issue.milestone, Some(w.hub_milestone("Beta").number));
}

#[tokio::test]
async fn two_way_chosen_in_the_app_publishes_a_planned_task() {
    let w = quiet_world().await;
    let answer = w
        .ask(format!(
            r#"mutation {{ setRepoIssueSync(id: "{}", mode: "two_way") {{ issueSync }} }}"#,
            w.base.repo
        ))
        .await;
    assert_eq!(answer["setRepoIssueSync"]["issueSync"], "two_way");
    a_planned_task_becomes_an_issue(&w).await;
}

#[tokio::test]
async fn two_way_chosen_with_the_tool_publishes_a_planned_task() {
    let w = quiet_world().await;
    let answer = w
        .tool(
            "set_issue_sync",
            json!({ "repository": w.base.repo, "mode": "two_way" }),
        )
        .await;
    assert_eq!(answer["issue_sync"], "two_way");
    a_planned_task_becomes_an_issue(&w).await;
}

/// The hub milestones of `milestone`, which the app and `list_milestones` must
/// give alike.
async fn on_hubs(w: &SyncWorld, milestone: Uuid) -> Value {
    let entry = |list: &Value| {
        let mut entries = list.as_array().expect("a list of milestones").iter();
        let found = entries.find(|entry| entry["id"] == json!(milestone));
        found.expect("the milestone is listed").clone()
    };
    let workspace = w.workspace;
    let shown = w
        .ask(format!(
            r#"{{ milestones(workspaceId: "{workspace}") {{ id hubMilestones {{ repository number url }} }} }}"#
        ))
        .await;
    let shown = entry(&shown["milestones"])["hubMilestones"].clone();
    let listed = w
        .tool("list_milestones", json!({ "workspace": workspace }))
        .await;
    assert_eq!(
        entry(&listed["milestones"]).get("hub_milestones"),
        Some(&shown),
        "list_milestones answers what hubMilestones does"
    );
    shown
}

/// Both orders are tried, so neither the repositories' names nor their own age
/// can pass for the age of the hub milestones.
#[tokio::test]
async fn a_milestone_names_each_repository_it_is_on_oldest_first() {
    for other_first in [false, true] {
        let mut w = two_way_world().await;
        let (other, other_hub) = w.other_repo().await;
        // So that the two hubs number the milestone differently.
        other_hub.file_milestone("Theirs");
        let milestone = w.milestone().await;
        let unsent = w.milestone_named("Gamma").await;
        assert_eq!(on_hubs(&w, milestone).await, json!([]));

        let mut order = [(w.base.repo, "widgets", 1), (other, "gadgets", 2)];
        if other_first {
            order.reverse();
        }
        let mut expected = Vec::new();
        for (repo, name, number) in order {
            w.task_in(repo, "Ours", milestone).await;
            w.round().await;
            let url = w.hub_milestones_of(repo).await[0].url.clone();
            expected.push(json!({ "repository": name, "number": number, "url": url }));
            assert_eq!(on_hubs(&w, milestone).await, json!(expected));
        }
        assert_eq!(on_hubs(&w, unsent).await, json!([]), "it was never sent");
    }
}
