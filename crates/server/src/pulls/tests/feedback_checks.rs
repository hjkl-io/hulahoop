//! Which checks a rework turn is told about, in which order, and what is left
//! of one whose annotations GitHub would not give.

use super::*;

fn run(id: i64, status: &str, conclusion: Value) -> Value {
    json!({ "id": id, "name": format!("run {id}"), "status": status, "conclusion": conclusion })
}

fn commit_status(context: &str, state: &str) -> Value {
    json!({ "context": context, "state": state })
}

#[tokio::test]
async fn failing_runs_come_before_failing_statuses_and_nothing_else_is_named() {
    let world = feedback_world().await;
    {
        let mut fake = world.fake.lock().unwrap();
        fake.checks.insert(
            "sha1".into(),
            vec![
                run(1, "completed", json!("success")),
                run(2, "completed", json!("timed_out")),
                run(3, "completed", json!("neutral")),
                run(4, "in_progress", Value::Null),
                run(5, "completed", json!("skipped")),
                run(6, "completed", Value::Null),
                run(7, "completed", json!("cancelled")),
            ],
        );
        fake.statuses.insert(
            "sha1".into(),
            json!({ "state": "failure", "statuses": [
                commit_status("lint", "failure"),
                commit_status("preview", "pending"),
                commit_status("docs", "success"),
                commit_status("deploy", "error"),
            ] }),
        );
    }
    let input = world
        .engine
        .pull_request_feedback(world.repo, 1)
        .await
        .unwrap()
        .expect("failing checks are a section");
    let named: Vec<(&str, &str)> = input
        .checks
        .iter()
        .map(|check| (check.name.as_str(), check.conclusion.as_str()))
        .collect();
    assert_eq!(
        named,
        [
            ("run 2", "timed_out"),
            ("run 6", ""),
            ("run 7", "cancelled"),
            ("lint", "failure"),
            ("deploy", "error"),
        ]
    );
}

#[tokio::test]
async fn a_check_whose_annotations_cannot_be_read_arrives_without_them() {
    let world = feedback_world().await;
    {
        let mut fake = world.fake.lock().unwrap();
        fake.annotations_broken = true;
        let mut failing = run(15, "completed", json!("failure"));
        failing["output"] = json!({ "title": "2 new alerts", "annotations_count": 2 });
        fake.checks.insert("sha1".into(), vec![failing]);
    }
    let input = world
        .engine
        .pull_request_feedback(world.repo, 1)
        .await
        .unwrap()
        .expect("the check still fails");
    assert_eq!(input.checks.len(), 1);
    assert_eq!(input.checks[0].title.as_deref(), Some("2 new alerts"));
    assert!(input.checks[0].annotations.is_empty());
    let asked = world.fake.lock().unwrap().requests.clone();
    assert!(asked
        .iter()
        .any(|asked| asked.path == "/repos/acme/widgets/check-runs/15/annotations"));
}
