//! What a run spent: its tokens, the peak hours that price them and the
//! metrics stored when it ends.

use crate::db::Db;
use crate::engine::Engine;
use crate::failures::kind;
use crate::model::Run;
use crate::models;
use crate::models::ListPrice;
use crate::services::runs::RunMetrics;
use crate::services::RunService;
use anyhow::Result;
use hulahoop_core::pricing;
use hulahoop_core::pricing::Peak;
use hulahoop_core::usage;
use hulahoop_core::usage::Metrics;
use hulahoop_core::StopKind;
use std::collections::HashMap;
use std::env;
use std::path;
use std::path::Path;
use std::time;
use std::time::{Duration, Instant};
use tokio::fs;
use tokio::task;

#[cfg(test)]
pub(super) async fn spent_tokens(artifact_dir: &path::Path, tail: Option<&str>) -> (i64, i64) {
    let usage = spent_metrics(artifact_dir, tail, Vec::new()).await;
    (usage.input_total(), usage.output)
}

/// The peak hours OpenCode Go publishes, as last read.
#[derive(Default)]
pub(super) struct PeakHours {
    read_at: Option<Instant>,
    by_model: HashMap<String, Vec<Peak>>,
}

/// How long the published peak hours are believed before they are read again.
const PEAK_HOURS_FRESH_FOR: time::Duration = Duration::from_secs(6 * 60 * 60);

/// `HULAHOOP_OPENCODE_MODELS` moves it; a test engine reads nothing unless
/// the test says where.
pub(super) fn opencode_models_url() -> String {
    if cfg!(test) {
        return String::new();
    }
    env::var("HULAHOOP_OPENCODE_MODELS")
        .unwrap_or_else(|_| "https://opencode.ai/inference/go/v1/models".to_string())
}

impl Engine {
    /// The hours at which `model` costs more than its list price. Only
    /// OpenCode Go publishes any; every other model has none. The list is
    /// public, read at most every few hours, and a read that fails leaves the
    /// last answer standing: a cost is then counted at list price, as before.
    pub(crate) async fn peak_hours(&self, model: &str) -> Vec<Peak> {
        let Some(id) = model.strip_prefix("opencode-go/") else {
            return Vec::new();
        };
        if self.opencode_models_url.is_empty() {
            return Vec::new();
        }
        let mut peaks = self.opencode_peaks.lock().await;
        let stale = peaks
            .read_at
            .is_none_or(|at| at.elapsed() >= PEAK_HOURS_FRESH_FOR);
        if stale {
            // Whatever happens, do not ask again on the very next run.
            peaks.read_at = Some(Instant::now());
            match read_peak_hours(&self.opencode_models_url).await {
                Ok(by_model) => peaks.by_model = by_model,
                Err(error) => {
                    tracing::warn!(%error, "could not read OpenCode Go's prices; costs are counted at list price");
                }
            }
        }
        peaks.by_model.get(id).cloned().unwrap_or_default()
    }

    /// What a run spent, read from its transcript, with a peak-hours price
    /// applied where the run's model has one.
    pub(crate) async fn run_usage(&self, run: &Run, tail: Option<&str>) -> Metrics {
        let peaks = self.peak_hours(&run.model).await;
        spent_metrics(Path::new(&run.artifact_dir), tail, peaks).await
    }
}

async fn read_peak_hours(url: &str) -> Result<HashMap<String, Vec<Peak>>> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?;
    let listing: serde_json::Value = http
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut by_model = HashMap::new();
    for model in listing["data"].as_array().into_iter().flatten() {
        let (Some(id), Some(cost)) = (model["id"].as_str(), model.get("cost")) else {
            continue;
        };
        let peaks = pricing::peaks(cost);
        if !peaks.is_empty() {
            by_model.insert(id.to_string(), peaks);
        }
    }
    Ok(by_model)
}

/// The tokens a run's adapter reported into its `agent.jsonl`, summed over the
/// run's finished messages. The transcript the run already wrote holds the whole
/// stream, so a runner that could only send the tail is still counted from its
/// file; an `agent.jsonl` the runner opened but never filled falls back to that
/// tail. Every path that finishes a run reads through here, so a cancelled or
/// reaped run reports what it spent too.
pub(super) async fn spent_metrics(
    artifact_dir: &path::Path,
    tail: Option<&str>,
    peaks: Vec<Peak>,
) -> Metrics {
    let written = fs::read_to_string(artifact_dir.join("agent.jsonl"))
        .await
        .unwrap_or_default();
    let stream = if written.trim().is_empty() {
        tail.unwrap_or_default().to_string()
    } else {
        written
    };
    task::spawn_blocking(move || {
        if peaks.is_empty() {
            usage::metrics(&stream)
        } else {
            usage::metrics_priced(&stream, &|_, at| pricing::factor_at(&peaks, at))
        }
    })
    .await
    .unwrap_or_default()
}

/// The model a harness reported, under the same name Hulahoop configures it by.
/// Pi reports `qwen3.8-flash` for `opencode-go/qwen3.8-flash`, Claude Code
/// `claude-sonnet-5-5` for `sonnet`; without the provider one model would be
/// counted under two names.
pub(crate) fn qualified_model(configured: &str, adapter: Option<&str>, reported: &str) -> String {
    if reported.contains('/') || reported == "mixed" {
        return reported.to_owned();
    }
    match configured.split_once('/') {
        Some((provider, _)) => format!("{provider}/{reported}"),
        None if adapter == Some("claude_code") => format!("anthropic/{reported}"),
        None => reported.to_owned(),
    }
}

/// An estimate that counts cached input, and one that could not.
pub(super) const ESTIMATE_FROM_TOKENS: &str = "estimate_from_tokens";
pub(super) const ESTIMATE_WITHOUT_CACHE: &str = "catalogue_estimate_excludes_cache";

/// What measured tokens cost at list price, and which kind of estimate it is.
/// `rates` are dollars per million fresh input and output tokens; `list`
/// supplies the cached-input rates when the catalogue publishes them. Most of
/// what an agent reads is cached input, so an estimate that leaves it out is
/// far too low, and says so in its name.
pub(super) fn estimate(
    usage: &Metrics,
    rates: Option<(f64, f64)>,
    list: Option<ListPrice>,
) -> Option<(f64, &'static str)> {
    if !usage.measured {
        return None;
    }
    let (input, output) = rates?;
    let (read, written) = (
        usage.cache_read.unwrap_or(0),
        usage.cache_write.unwrap_or(0),
    );
    let fresh = usage.input as f64 * input + usage.output as f64 * output;
    let read_rate = list.and_then(|price| price.cache_read);
    let write_rate = list.and_then(|price| price.cache_write);
    // Every cached token that was counted has a price, or the estimate is
    // the partial kind.
    let priced = (read == 0 || read_rate.is_some()) && (written == 0 || write_rate.is_some());
    let cached =
        read as f64 * read_rate.unwrap_or(0.0) + written as f64 * write_rate.unwrap_or(0.0);
    let source = if priced {
        ESTIMATE_FROM_TOKENS
    } else {
        ESTIMATE_WITHOUT_CACHE
    };
    Some(((fresh + cached) / 1_000_000.0, source))
}

pub(super) async fn persist_run_metrics(
    db: &Db,
    run: &Run,
    usage: &Metrics,
    stop: Option<StopKind>,
    error: Option<&str>,
) -> Result<()> {
    let actual_model = usage
        .actual_model
        .as_deref()
        .map(|reported| qualified_model(&run.model, run.adapter_snapshot.as_deref(), reported));
    // With no cost from the harness (a run cut off before its closing
    // summary), the tokens are priced at list. The prices are the ones the run
    // was queued with when it ran the model it was configured for; a run whose
    // harness names its own model (Claude Code's `sonnet`) is priced from the
    // catalogue entry of the model it reports.
    let ran_configured = actual_model
        .as_deref()
        .is_none_or(|actual| actual == run.model);
    let list = models::list_price(actual_model.as_deref().unwrap_or(&run.model));
    let rates = if ran_configured {
        run.price_in_per_million.zip(run.price_out_per_million)
    } else {
        None
    }
    .or(list.map(|price| (price.input, price.output)));
    let estimate = estimate(usage, rates, list);
    let estimated = estimate.map(|(cost, _)| cost);
    let never_started = run.started_at.is_none() && !usage.measured;
    let cost = if never_started {
        Some(0.0)
    } else {
        usage.reported_cost_usd.or(estimated)
    };
    let source = if never_started {
        Some("never_started")
    } else if usage.reported_cost_usd.is_some() {
        Some("reported")
    } else if let Some((_, source)) = estimate {
        Some(source)
    } else {
        None
    };
    let cash = if never_started {
        Some(0.0)
    } else {
        match run.billing_source.as_deref() {
            // Only an adapter-reported charge is actual API cash. Catalogue
            // estimates remain API-equivalent until the provider confirms them.
            Some("api") => usage.reported_cost_usd,
            Some("subscription") => Some(0.0),
            _ => None,
        }
    };
    let failure = kind::category(stop, error);
    RunService::new(db)
        .record_metrics(
            run.id,
            RunMetrics {
                tokens_in: usage.input_total(),
                tokens_out: usage.output,
                cache_read_tokens: usage.measured.then_some(usage.cache_read.unwrap_or(0)),
                cache_write_tokens: usage.measured.then_some(usage.cache_write.unwrap_or(0)),
                model_turns: usage.turns,
                tool_calls: usage.tool_calls,
                actual_model: actual_model.as_deref(),
                api_equivalent_usd: cost,
                actual_cost_usd: cash,
                cost_source: source,
                failure_category: failure,
            },
        )
        .await
}
