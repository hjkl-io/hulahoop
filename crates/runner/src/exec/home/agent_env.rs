//! The environment an agent starts in: an allowlist, the run's home and its checkout.

use super::credential::apply_credential;
use super::seed::seed_home;
use super::*;
use crate::environment::{self, Environment};
use std::env;
use std::fs;

/// The agent's environment is the v0 boundary: an allowlist, a scratch home, and
/// a checkout. Nothing from the user's shell comes through.
pub(in crate::exec) fn agent_env(
    spec: &Value,
    checkout: &Path,
    data_dir: &Path,
    home: &Path,
    confine: Option<&Confinement>,
    tree_env: &dyn Environment,
) -> Result<Vec<(String, String)>> {
    seed_home(home);
    let checkout = fs::canonicalize(checkout).unwrap_or_else(|_| checkout.to_path_buf());
    let checkout = checkout.as_path();

    // Inside the sandbox the confinement has already asked the environment,
    // and `apply` below puts the PATH it can see in place of this one.
    let path = match confine {
        Some(_) => String::new(),
        None => tree_env
            .tool_path(checkout, None)
            .unwrap_or_else(|| env::var("PATH").unwrap_or_default()),
    };
    let mut env: Vec<(String, String)> = vec![
        ("PATH".into(), path),
        ("HOME".into(), home.to_string_lossy().to_string()),
        (
            "TMPDIR".into(),
            env::temp_dir().to_string_lossy().to_string(),
        ),
        ("NO_COLOR".into(), "1".into()),
        (
            "HULAHOOP_INPUT".into(),
            spec["input_path"].as_str().unwrap_or_default().into(),
        ),
        (
            "HULAHOOP_CHECKOUT".into(),
            checkout.to_string_lossy().to_string(),
        ),
        (
            "HULAHOOP_RUN_ID".into(),
            spec["run_id"].as_str().unwrap_or_default().into(),
        ),
        (
            "HULAHOOP_AGENT".into(),
            spec["agent_name"].as_str().unwrap_or_default().into(),
        ),
        (
            "HULAHOOP_BASE_BOOKMARK".into(),
            spec["base_bookmark"].as_str().unwrap_or("main").into(),
        ),
        (
            "HULAHOOP_ARTIFACT_DIR".into(),
            spec["artifact_dir"].as_str().unwrap_or_default().into(),
        ),
    ];
    // What every environment shares with the runner, so what the runner set
    // up for the checkout holds for the agent though HOME is the run's own.
    env.extend(environment::machine_variables(data_dir));
    // The fake adapter is a script the developer points at; passing its path
    // through the allowlist keeps `env_clear` honest for real adapters.
    if let Ok(script) = env::var("HULAHOOP_FAKE_SCRIPT") {
        env.push(("HULAHOOP_FAKE_SCRIPT".into(), script));
    }
    apply_credential(&mut env, spec, home)?;
    // The commit says who wrote it. jj reads its identity from the environment,
    // so the agent commits under its own name even where the runner's identity is
    // the machine's. The team is named in the workflow, so the commit carries the
    // agent's name: `Test Author` becomes `hulahoop-dev-test-author`.
    let agent_name = spec["commit_agent_name"].as_str();
    env.push((
        "JJ_USER".into(),
        hulahoop_core::commit_name(spec["commit_app_slug"].as_str(), agent_name),
    ));
    env.push((
        "JJ_EMAIL".into(),
        hulahoop_core::commit_email(
            spec["commit_app_id"].as_str(),
            spec["commit_app_slug"].as_str(),
            agent_name,
        ),
    ));
    // An installation token for the run's repository; absent for a repo-less run or a refused mint, because a
    // variable holding an empty credential is worse than one that is not set.
    if let Some(token) = spec["github_token"]
        .as_str()
        .filter(|token| !token.is_empty())
    {
        env.push(("GITHUB_TOKEN".into(), token.to_string()));
        env.push(("GH_TOKEN".into(), token.to_string()));
    }
    // The MCP endpoint and the run token that opens it go together: one without
    // the other is of no use to the agent.
    let mcp_url = spec["mcp_url"].as_str().filter(|url| !url.is_empty());
    let mcp_token = spec["mcp_token"].as_str().filter(|token| !token.is_empty());
    if let (Some(url), Some(token)) = (mcp_url, mcp_token) {
        env.push(("HULAHOOP_MCP_URL".into(), url.to_string()));
        env.push(("HULAHOOP_MCP_TOKEN".into(), token.to_string()));
    }
    if let Some(confine) = confine {
        confine.apply(&mut env);
    }
    Ok(env)
}
