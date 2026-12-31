//! Acceptance tests for "Set how sure the decision model must be where it is
//! connected": setting and reading the bar.
//!
//! The contract these tests fix:
//! - `decisionSetup` and `read_decision_model` give the bar of the chosen
//!   source and its range; 0.80 when none was set or the stored one is not a
//!   bar.
//! - `setDecisionBar` and `set_decision_bar` go through one method: the same
//!   refusals, word for word, and the same stored value.
//! - The range is 0.50 to 0.99; a value in it is kept to two decimals.
//! - Only an owner sets it, and only on a connected source.
//! - Each source keeps its own bar; a new key keeps it, a disconnect forgets
//!   it.
//! - No constant decides a reading: the default is written once.

use super::{fixture, Fixture, DECISION_KEY};
use hulahoop_server::auth::{self, CurrentUser};
use hulahoop_server::services::SettingService;
use hulahoop_server::{decision, gql};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const NOT_CONNECTED: &str = "connect a decision model before setting how sure it must be";
const NOT_AN_OWNER: &str = "only an owner can do that";

fn outside(given: &str) -> String {
    format!(
        "how sure the decision model must be is a number from 0.50 to 0.99; {given} is outside it"
    )
}

impl Fixture {
    async fn owner(&self) -> Uuid {
        self.engine.db.local_user_id().await.unwrap()
    }

    /// A person of the workspace who is not an owner.
    async fn member(&self) -> Uuid {
        let member = Uuid::now_v7();
        sqlx::query("insert into users (id, email, name, created_at) values (?, 'bo@example.com', 'Bo', '2026-01-01T00:00:00Z')")
            .bind(member)
            .execute(&self.engine.db.pool)
            .await
            .unwrap();
        sqlx::query(
            "insert into workspace_members (workspace_id, user_id, role) values (?, ?, 'member')",
        )
        .bind(self.workspace)
        .bind(member)
        .execute(&self.engine.db.pool)
        .await
        .unwrap();
        member
    }

    /// `setDecisionBar(bar)` as `user`: the bar it answers, or the refusal.
    async fn app_sets(&self, user: Uuid, bar: f64) -> Result<Value, String> {
        let mutation = format!("mutation {{ setDecisionBar(bar: {bar}) {{ bar }} }}");
        let request = async_graphql::Request::new(mutation).data(CurrentUser { id: user });
        let response = gql::build_schema(self.engine.clone())
            .execute(request)
            .await;
        if let Some(error) = response.errors.first() {
            return Err(error.message.clone());
        }
        Ok(response.data.into_json().unwrap()["setDecisionBar"]["bar"].clone())
    }

    /// `set_decision_bar {bar}` as `user`: the bar it answers, or the refusal.
    async fn tool_sets(&self, user: Uuid, bar: f64) -> Result<Value, String> {
        let token = auth::create_api_token(&self.engine.db, user, "mcp")
            .await
            .unwrap()
            .1;
        self.call(&token, "set_decision_bar", json!({"bar": bar}))
            .await
            .map(|model| model["bar"].clone())
    }

    /// The bar the app shows.
    async fn bar(&self) -> Value {
        let shown = self
            .gql("{ decisionSetup { bar } }".into())
            .await
            .expect("decisionSetup.bar is served");
        shown["decisionSetup"]["bar"].clone()
    }

    /// Both ways of setting the bar refuse `bar` in the words of `refusal`,
    /// and the stored one stays.
    async fn assert_both_refuse(&self, user: Uuid, bar: f64, refusal: &str) {
        let before = self.bar().await;
        assert_eq!(self.app_sets(user, bar).await, Err(refusal.to_string()));
        assert_eq!(self.tool_sets(user, bar).await, Err(refusal.to_string()));
        assert_eq!(self.bar().await, before, "a refusal changes nothing");
    }

    /// Chooses who serves the model without asking it anything.
    async fn choose_source(&self, source: &str) {
        let settings = SettingService::new(&self.engine.db);
        settings.set("decision_go_model", "jev-1.14").await.unwrap();
        settings.set("decision_source", source).await.unwrap();
    }
}

/// A connection nobody set a bar on acts at 0.80, and both reads say the
/// range beside it. A person's tool never gives the key.
#[tokio::test]
async fn an_unset_bar_reads_0_8_with_its_range() {
    let f = fixture().await;
    f.connect_model().await;

    let shown = f
        .gql("{ decisionSetup { bar barMin barMax } }".into())
        .await
        .expect("the setup says its bar");
    assert_eq!(
        shown["decisionSetup"],
        json!({"bar": 0.8, "barMin": 0.5, "barMax": 0.99})
    );
    let read = f
        .person("read_decision_model", json!({}))
        .await
        .expect("read_decision_model");
    assert_eq!(
        read,
        json!({"active": true, "source": "openrouter", "model": decision::DEFAULT_MODEL,
            "bar": 0.8, "bar_min": 0.5, "bar_max": 0.99})
    );
    assert!(!read.to_string().contains(DECISION_KEY), "{read}");
}

/// What one way sets, the other reads.
#[tokio::test]
async fn the_app_and_the_tool_set_the_same_bar() {
    let f = fixture().await;
    f.connect_model().await;
    let owner = f.owner().await;

    assert_eq!(f.app_sets(owner, 0.9).await, Ok(json!(0.9)));
    let read = f.person("read_decision_model", json!({})).await.unwrap();
    assert_eq!(read["bar"], 0.9, "{read}");

    assert_eq!(f.tool_sets(owner, 0.65).await, Ok(json!(0.65)));
    assert_eq!(f.bar().await, 0.65);
}

/// Done when 2: a value outside the range is refused by the resolver and by
/// the person tool with the same words.
#[tokio::test]
async fn a_bar_outside_the_range_is_refused_in_the_same_words() {
    let f = fixture().await;
    f.connect_model().await;
    let owner = f.owner().await;
    f.app_sets(owner, 0.7).await.expect("0.7 is in the range");

    for (bar, given) in [
        (1.2, "1.2"),
        (1.0, "1"),
        (0.995, "0.995"),
        (0.49, "0.49"),
        (0.0, "0"),
        (-0.8, "-0.8"),
    ] {
        f.assert_both_refuse(owner, bar, &outside(given)).await;
    }
}

/// Both ends of the range are in it, and a value is kept to two decimals.
#[tokio::test]
async fn the_ends_of_the_range_are_kept_and_the_rest_rounded() {
    let f = fixture().await;
    f.connect_model().await;
    let owner = f.owner().await;
    for (given, kept) in [(0.5, 0.5), (0.99, 0.99), (0.834, 0.83)] {
        let answer = f.app_sets(owner, given).await;
        assert_eq!(answer, Ok(json!(kept)), "{given}");
        assert_eq!(f.bar().await, kept, "{given}");
    }
}

/// A member who is not an owner is refused by both in the same words.
#[tokio::test]
async fn only_an_owner_sets_the_bar() {
    let f = fixture().await;
    f.connect_model().await;
    let member = f.member().await;
    f.assert_both_refuse(member, 0.9, NOT_AN_OWNER).await;
}

/// With the chosen source not connected there is nothing to set the bar on.
/// The fixture's OpenCode Go key is stored but does not serve the model.
#[tokio::test]
async fn setting_the_bar_needs_a_connected_model() {
    let f = fixture().await;
    let owner = f.owner().await;
    f.assert_both_refuse(owner, 0.9, NOT_CONNECTED).await;
    assert_eq!(f.bar().await, 0.8, "the default when nothing is connected");
}

/// Pasting a new key keeps the bar; disconnecting forgets it.
#[tokio::test]
async fn a_new_key_keeps_the_bar_and_a_disconnect_forgets_it() {
    let f = fixture().await;
    f.connect_model().await;
    let owner = f.owner().await;
    f.app_sets(owner, 0.9).await.expect("the bar is set");

    f.connect_model().await;
    assert_eq!(f.bar().await, 0.9, "after a new key");

    f.engine.clear_connection(decision::ENTRY).await.unwrap();
    f.connect_model().await;
    assert_eq!(f.bar().await, 0.8, "after a disconnect");
}

/// Each source keeps its own bar, so switching back is one step.
#[tokio::test]
async fn each_source_keeps_its_own_bar() {
    let f = fixture().await;
    f.connect_model().await;
    let owner = f.owner().await;
    f.app_sets(owner, 0.9).await.expect("OpenRouter's bar");

    f.choose_source("opencode-go").await;
    assert_eq!(f.bar().await, 0.8, "OpenCode Go has none yet");
    f.app_sets(owner, 0.7).await.expect("OpenCode Go's bar");
    assert_eq!(f.bar().await, 0.7);

    f.choose_source("openrouter").await;
    assert_eq!(f.bar().await, 0.9);
}

/// A stored number that is not a bar reads as the default, never as itself.
#[tokio::test]
async fn a_stored_number_outside_the_range_reads_as_the_default() {
    let f = fixture().await;
    f.connect_model().await;
    for stored in [0.0, 7.0] {
        sqlx::query("update connectors set decision_bar = ? where provider = ?")
            .bind(stored)
            .bind(decision::PROVIDER)
            .execute(&f.engine.db.pool)
            .await
            .expect("connectors.decision_bar exists");
        assert_eq!(f.bar().await, 0.8, "{stored}");
    }
}

/// The Rust sources at `path`, each once, tests left out: the file and the
/// folder of its parts.
fn sources(path: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    if path.with_extension("rs").is_file() {
        found.insert(path.with_extension("rs"));
    }
    let Ok(parts) = fs::read_dir(path) else {
        return found;
    };
    for part in parts.map(|entry| entry.unwrap().path()) {
        if part.is_dir() && !part.ends_with("tests") {
            found.extend(sources(&part));
        } else if part.extension().is_some_and(|extension| extension == "rs") {
            found.insert(part);
        }
    }
    found
}

/// Done when 3: no `THRESHOLD` weighs a reading, and the default is written
/// in one place.
#[test]
fn no_constant_decides_a_reading_and_the_default_is_written_once() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut defaults = Vec::new();
    for reader in [
        "decision",
        "decisions",
        "failures",
        "stuck",
        "split_proposals",
        "lumi/notes",
        "engine/turn_reading",
    ] {
        let files = sources(&src.join(reader));
        assert!(!files.is_empty(), "{reader} has moved; name it here");
        for file in files {
            for line in fs::read_to_string(&file).unwrap().lines() {
                let code = line.split("//").next().unwrap_or_default();
                let at = format!("{}: {line}", file.display());
                assert!(!code.contains("THRESHOLD"), "{at}");
                if code.contains("0.8") {
                    defaults.push(at);
                }
            }
        }
    }
    assert_eq!(defaults.len(), 1, "one default: {defaults:#?}");
}
