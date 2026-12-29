//! The completion a runner posts for a run, and what is read out of it.

use crate::engine::null_default::null_as_default;
#[cfg(test)]
use crate::engine::Engine;
#[cfg(test)]
use crate::services::RunService;
#[cfg(test)]
use uuid::Uuid;

/// The completion payload a runner posts. `diff` is the unified diff the runner
/// captured, because the server is the only process that writes artifacts.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct RunCompletion {
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
    /// Why the run stopped, a `StopKind` name. Kept as text so a name from a
    /// newer runner reads as none instead of refusing the whole report.
    #[serde(default)]
    pub stop_kind: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub diff: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub changed_paths: Vec<String>,
    #[serde(default)]
    pub commit: Option<String>,
    /// Legacy: what an old runner read out of the closing message. Honoured
    /// only for a run created before the cutover that recorded no result
    /// through the tools (see `Engine::legacy_marker_run`); a current runner
    /// never sends it.
    #[serde(default)]
    pub question: Option<String>,
    /// Legacy, as `question`.
    #[serde(default)]
    pub verdict: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub body: String,
    /// The runner asked the turn once more, in the same session, to make the
    /// tool call it owed.
    #[serde(default, deserialize_with = "null_as_default")]
    pub reminded: bool,
    /// The runner started the turn once more, in the same session, after its
    /// harness quit on an error.
    #[serde(default, deserialize_with = "null_as_default")]
    pub tried_again: bool,
    /// The harness's last ending was its own expired-session error, which
    /// the runner recognised from the harness's output.
    #[serde(default, deserialize_with = "null_as_default")]
    pub session_expired: bool,
    /// The text of `plan.md` the turn left in its artifact directory.
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub artifact_limit_hit: bool,
    /// The last lines the agent wrote, so a failure can quote the adapter instead of
    /// saying "it exited".
    #[serde(default)]
    pub transcript: Option<String>,
    /// Who the runner wrote into the commit. Reported so a run that fell back to
    /// the human's identity is visible instead of inferred.
    #[serde(default)]
    pub commit_name: Option<String>,
    #[serde(default)]
    pub commit_email: Option<String>,
    /// What the runner measured of the run's process group and checkout;
    /// absent when it could not tell.
    #[serde(default, rename = "peakMemoryBytes")]
    pub peak_memory_bytes: Option<i64>,
    #[serde(default, rename = "cpuCores")]
    pub cpu_cores: Option<f64>,
    #[serde(default, rename = "diskGrowthBytes")]
    pub disk_growth_bytes: Option<i64>,
    /// What the memory and cores were measured over: `tree` for everything
    /// the run started. Absent from a runner that measures the agent's own
    /// process group only, whose numbers are kept and not predicted from.
    #[serde(default, rename = "resourceScope")]
    pub resource_scope: Option<String>,
    /// The most memory one process of the run held, and the cores the run
    /// was allowed when its memory peaked.
    #[serde(default, rename = "peakProcessBytes")]
    pub peak_process_bytes: Option<i64>,
    #[serde(default, rename = "coresAllowed")]
    pub cores_allowed: Option<f64>,
    /// The sandbox the runner ran the turn in: its fingerprint, or `off`.
    #[serde(default)]
    pub sandbox: Option<String>,
    /// The files that define the repository's environment, as the runner's
    /// environment names them. A diff that changes one is flagged.
    #[serde(default, deserialize_with = "null_as_default")]
    pub environment_files: Vec<String>,
    /// The lines the uncut diff adds and removes, as the runner counted them.
    /// Absent from an older runner.
    #[serde(default)]
    pub additions: Option<i64>,
    #[serde(default)]
    pub deletions: Option<i64>,
}

/// The provider's own refusal, when the adapter recorded one. pi reports a rejected
/// model as a transcript line and an exit code of 0, which is why this looks at the
/// text instead of the status.
pub(super) fn adapter_failure(payload: &RunCompletion) -> Option<String> {
    let transcript = payload.transcript.as_deref().unwrap_or_default();
    let marker = "\"finalError\":\"";
    let start = transcript.rfind(marker)? + marker.len();
    let rest = &transcript[start..];
    let end = rest.find("\"}").or_else(|| rest.find('"'))?;
    let reason = rest[..end].trim();
    if reason.is_empty() {
        return None;
    }
    Some(reason.to_string())
}

/// Records a turn result for `run` as the `record_verdict` and
/// `ask_question` tools do: the only way a turn says how it ended.
#[cfg(test)]
pub(crate) async fn record_turn_result(
    engine: &Engine,
    run: Uuid,
    verdict: Option<&str>,
    question: Option<&str>,
) {
    RunService::new(&engine.db)
        .record_result(run, verdict, question)
        .await
        .unwrap();
}
