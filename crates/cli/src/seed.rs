//! `hulahoop seed`: registers a repository with a running server, as a
//! project with its first agents.

use anyhow::{bail, Context, Result};
use hulahoop_core::contract;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::{env, fs};

#[expect(
    clippy::too_many_lines,
    reason = "longer than the limit when it was set; split it"
)]
pub(super) async fn seed(args: &[String]) -> Result<()> {
    let mut repo = None;
    let mut name = None;
    let mut data_dir = env::var_os("HULAHOOP_DATA")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/hulahoop"))
        })
        .context("cannot locate the data directory; set HULAHOOP_DATA")?;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--repo" => {
                index += 1;
                repo = args.get(index).cloned();
            }
            "--name" => {
                index += 1;
                name = args.get(index).cloned();
            }
            "--data-dir" => {
                index += 1;
                data_dir = args
                    .get(index)
                    .map(PathBuf::from)
                    .context("--data-dir needs a path")?;
            }
            // A bare argument is the repo, so `hulahoop seed ~/src/thing` works.
            other if !other.starts_with('-') && repo.is_none() => {
                repo = Some(other.to_string());
            }
            other => bail!("unknown argument {other}"),
        }
        index += 1;
    }

    let repo = clone_source(&repo.context("--repo is required")?)?;
    let name = name.unwrap_or_else(|| {
        repo.trim_end_matches('/')
            .rsplit(['/', ':'])
            .next()
            .map(|n| n.trim_end_matches(".git").to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "project".into())
    });

    let connection_path = contract::connection_file(&data_dir);
    let connection: Value =
        serde_json::from_slice(&fs::read(&connection_path).with_context(|| {
            format!(
                "read {} — is the server running?",
                connection_path.display()
            )
        })?)?;
    let port = connection["port"]
        .as_u64()
        .context("connection.json has no port")?;
    let token = connection["token"]
        .as_str()
        .context("connection.json has no token")?
        .to_string();
    let http = reqwest::Client::new();

    let gql = |query: String| {
        let http = http.clone();
        let token = token.clone();
        async move {
            let response = http
                .post(format!("http://127.0.0.1:{port}/graphql"))
                .bearer_auth(token)
                .json(&json!({ "query": query }))
                .send()
                .await?;
            let value: Value = response.json().await?;
            if let Some(errors) = value.get("errors") {
                anyhow::bail!("{errors}");
            }
            Ok::<Value, anyhow::Error>(value)
        }
    };

    // Local mode has one workspace; the seed reuses it.
    let workspaces = gql("{ workspaces { id name } }".into()).await?;
    let workspace_id = workspaces["data"]["workspaces"][0]["id"]
        .as_str()
        .context("no workspace yet — start the app once so it seeds local mode")?
        .to_string();

    let project = gql(format!(
        "mutation {{ createProject(workspaceId: \"{workspace_id}\", name: \"{name}\") {{ id }} }}"
    ))
    .await?;
    let project_id = project["data"]["createProject"]["id"]
        .as_str()
        .context("createProject returned no id")?
        .to_string();

    let repo_json = gql(format!(
        "mutation {{ addRepo(projectId: \"{project_id}\", name: \"{name}\", remoteUrl: {}) {{ id vcs contractVersion }} }}",
        serde_json::to_string(&repo)?
    ))
    .await?;
    let repo_id = repo_json["data"]["addRepo"]["id"]
        .as_str()
        .context("addRepo returned no id")?
        .to_string();
    println!(
        "project {project_id} with repo {repo_id} ({})",
        repo_json["data"]["addRepo"]["vcs"].as_str().unwrap_or("?")
    );

    // Two pi agents and one claude agent. The names are what WORKFLOWS.md asks
    // for (`@Test Author`), and the document is the only thing that decides who
    // works a status.
    let mut agent_ids = Vec::new();
    for (agent_name, adapter, model) in [
        ("Test Author", "pi", "anthropic/claude-sonnet-4-5"),
        ("Implementer", "pi", "anthropic/claude-opus-4-5"),
        ("Reviewer", "claude_code", "sonnet"),
    ] {
        let created = gql(format!(
            "mutation {{ createAgent(workspaceId: \"{workspace_id}\", name: \"{agent_name}\", adapter: \"{adapter}\", model: \"{model}\") {{ id }} }}"
        ))
        .await?;
        let agent_id = created["data"]["createAgent"]["id"]
            .as_str()
            .context("createAgent returned no id")?
            .to_string();
        agent_ids.push(agent_id);
    }

    println!("agents created: {}", agent_ids.len());
    println!("cloned from: {repo}\nnext: create an issue in the app, or open it and press Start");
    Ok(())
}

/// What the server clones a seeded repository from. Hulahoop never works in the
/// given directory: a local repository is named by its absolute path, which
/// `jj git clone` takes like any url, and anything else is used as the url.
fn clone_source(repo: &str) -> Result<String> {
    let local = PathBuf::from(repo);
    if local.exists() {
        let absolute = local
            .canonicalize()
            .with_context(|| format!("reading the repository path {repo}"))?;
        return Ok(absolute.to_string_lossy().to_string());
    }
    if repo.contains("://") || repo.contains('@') {
        return Ok(repo.to_string());
    }
    bail!("{repo} is neither a local repository nor a url to clone from")
}
