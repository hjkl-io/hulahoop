//! The wording of the notes and comments the engine leaves on a task.

use crate::decision;
use crate::decisions::TurnReading;
use crate::github;

/// The pinned note a turn that recorded no verdict and no question leaves on
/// its task. A decision model's sure reading is quoted as a suggestion.
pub(super) fn waiting_note(
    agent: &str,
    reminded: bool,
    said_something: bool,
    reading: Option<&TurnReading>,
) -> String {
    let again = if reminded {
        ", and did not when asked once more"
    } else {
        ""
    };
    let shown = if said_something {
        format!("Its closing message is {agent}'s last message.")
    } else {
        "It left no closing message.".to_string()
    };
    let suggestion = reading
        .and_then(|reading| {
            let model = decision::short_name(&reading.model);
            match (reading.asks(), reading.finished()) {
                (Some((_, p)), _) => {
                    Some(format!(" {model} reads it as asking a person ({p:.2})."))
                }
                (None, Some((_, p))) => Some(format!(" {model} reads it as finished ({p:.2}).")),
                (None, None) => None,
            }
        })
        .unwrap_or_default();
    format!(
        "{agent} ended its turn without recording a verdict or a question{again}. {shown}{suggestion} Answer here to give it another turn with your answer, or move the task yourself."
    )
}

/// The sentence that names the GitHub app permission a job's error says is
/// missing, and what Hulahoop needs it for. `None` when the error names none.
pub(super) fn missing_permission_note(error: &str) -> Option<String> {
    let needed = github::missing_permission(error)?;
    let mut serves = needed.serves.chars();
    let serves = match serves.next() {
        Some(first) => first.to_lowercase().chain(serves).collect::<String>(),
        None => String::new(),
    };
    Some(format!(
        "the GitHub app is missing the `{}` permission ({}: {}), which Hulahoop needs for {serves}. \
         Grant it in the app's settings on GitHub and accept the request on the installation.",
        needed.key, needed.name, needed.level
    ))
}

/// What a task says when a GitHub job of its failed. A failed pull request
/// always says why; a review or a check watch only when a permission is missing,
/// since a check timeout is not news.
pub(super) fn failed_github_job_comment(kind: &str, error: &str) -> Option<String> {
    let note = missing_permission_note(error);
    match (kind, note) {
        ("open_pr", Some(note)) => Some(format!(
            "The pull request could not be opened: {note} The next approval or move into In review tries again.\n\nGitHub said: {error}"
        )),
        ("open_pr", None) => Some(format!("The pull request could not be opened: {error}")),
        ("review_pr", Some(note)) => Some(format!(
            "The review could not be posted: {note}\n\nGitHub said: {error}"
        )),
        ("watch_checks", Some(note)) => Some(format!(
            "The checks could not be read: {note}\n\nGitHub said: {error}"
        )),
        _ => None,
    }
}

/// The sentence in the cap refusal that says which runs were left out and why;
/// empty when none were.
pub(super) fn cap_excluded_note((cancelled, runner): (i64, i64)) -> String {
    let mut parts = Vec::new();
    if cancelled > 0 {
        parts.push(format!("{cancelled} cancelled by a person"));
    }
    if runner > 0 {
        parts.push(format!("{runner} lost to the runner or the server"));
    }
    if parts.is_empty() {
        return String::new();
    }
    format!(
        "{} more were not counted: {}. ",
        cancelled + runner,
        parts.join(", ")
    )
}
