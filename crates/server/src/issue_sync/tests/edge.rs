//! The world as the app and a person's tools reach it: through the GraphQL
//! schema and the MCP person tools, never an engine method.

use super::world::SyncWorld;
use crate::gql::testing::schema_as_owner;
use crate::mcp::call_as_person;
use crate::model::Issue;
use serde_json::{json, Value};

impl SyncWorld {
    /// What the schema answers the owner.
    pub(super) async fn ask(&self, document: String) -> Value {
        let schema = schema_as_owner(self.base.shared_engine().await).await;
        let response = schema.execute(document).await;
        assert!(response.errors.is_empty(), "{:?}", response.errors);
        response.data.into_json().unwrap()
    }

    /// What a person tool answers the owner.
    pub(super) async fn tool(&self, tool: &str, arguments: Value) -> Value {
        let user = self.user().await;
        call_as_person(&self.base.engine, user, tool, &arguments)
            .await
            .unwrap_or_else(|refused| panic!("{tool} was refused: {refused:#}"))
    }

    /// `fields` of a task, as the app reads them.
    pub(super) async fn read_issue(&self, task: &Issue, fields: &str) -> Value {
        let document = format!(r#"{{ issue(id: "{}") {{ {fields} }} }}"#, task.id);
        self.ask(document).await["issue"].clone()
    }

    /// Why a task is not on its hub, which GraphQL and `read_task` must say
    /// with the same word.
    pub(super) async fn hint(&self, task: &Issue) -> Value {
        let shown = self.read_issue(task, "hubIssueHint").await["hubIssueHint"].clone();
        let read = self
            .tool("read_task", json!({ "task": task.issue_key }))
            .await;
        assert_eq!(
            read.get("hub_issue_hint"),
            Some(&shown),
            "read_task answers what hubIssueHint does"
        );
        shown
    }
}
