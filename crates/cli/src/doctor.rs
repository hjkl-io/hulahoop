//! `hulahoop doctor`: what this machine has, whether a harness reaches the
//! tools, and where the database's schema stands.

use super::platform_data_dir;
use crate::requirements;
use crate::up::already_running;
use anyhow::{bail, Result};
use hulahoop_core::contract;
use hulahoop_runner::tools;
use hulahoop_server::db;
use serde_json::Value;
use std::{fs, path};

pub(super) async fn doctor() -> Result<()> {
    let probes = requirements::probes(&platform_data_dir()?).await?;
    let report = requirements::report(&probes);
    let tools_ok = report_tools(&platform_data_dir()?, &report.installed);
    let schema = report_schema().await?;
    if !(report.ok && tools_ok) {
        bail!("some prerequisites are missing");
    }
    schema?;
    println!("\nall prerequisites present");
    Ok(())
}

/// Prints whether a run of each installed harness reaches Hulahoop's tools,
/// by making the harness itself connect to the running server's endpoint.
/// No server running is a skip, not a failure. False when a harness failed.
fn report_tools(data_dir: &path::Path, installed: &[&str]) -> bool {
    let connection = contract::connection_file(data_dir);
    let live = already_running(&connection).and_then(|(url, _, _)| {
        let value: Value = serde_json::from_slice(&fs::read(&connection).ok()?).ok()?;
        Some((url, value.get("token")?.as_str()?.to_string()))
    });
    let Some((url, token)) = live else {
        println!(
            "skip  tools    no server is running on {}; start one with hulahoop up, then run doctor again",
            data_dir.display()
        );
        return true;
    };
    let endpoint = format!("{}/mcp", url.trim_end_matches('/'));
    let mut ok = true;
    for (name, adapter) in [
        ("pi", hulahoop_core::Adapter::Pi),
        ("claude", hulahoop_core::Adapter::ClaudeCode),
    ] {
        if !installed.contains(&name) {
            continue;
        }
        match tools::probe(adapter, &endpoint, &token) {
            Ok(text) => println!("ok    tools    {name}: {text}"),
            Err(reason) => {
                ok = false;
                println!("fail  tools    {name}: {reason}");
            }
        }
    }
    ok
}

/// Prints the schema line. A database from a newer binary is a failure, returned
/// rather than raised so the prerequisite verdict still prints first.
async fn report_schema() -> Result<Result<()>> {
    let data_dir = platform_data_dir()?;
    let Some(schema) = db::schema_version(&data_dir).await? else {
        println!("ok    schema   no database yet");
        return Ok(Ok(()));
    };
    let newest_applied = schema.newest_applied.unwrap_or_else(|| "none".into());
    if schema.ahead {
        println!(
            "fail  schema   {} migrations applied, newest {newest_applied}; this binary knows up to {}",
            schema.applied, schema.newest_known
        );
        return Ok(Err(anyhow::anyhow!(
            "the data directory holds a migration this binary does not have: \
             {} applied, newest {newest_applied}, but this binary's newest is {}",
            schema.applied,
            schema.newest_known
        )));
    }
    if schema.waiting > 0 {
        println!(
            "ok    schema   {} migrations applied, {} waiting; newest migration known is {}",
            schema.applied, schema.waiting, schema.newest_known
        );
        return Ok(Ok(()));
    }
    println!(
        "ok    schema   {} migrations applied; newest migration known is {}",
        schema.applied, schema.newest_known
    );
    Ok(Ok(()))
}
