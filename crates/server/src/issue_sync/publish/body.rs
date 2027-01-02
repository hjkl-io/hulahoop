//! The text of a published issue: the task's description and a footer that
//! names the task, to a person by its key and to Hulahoop by a marker. Also the
//! text of a posted comment: the comment and a line that names its writer.

use uuid::Uuid;

/// Most characters of a description an issue carries, and of a comment's text.
/// GitHub refuses a text longer than 65 536.
const DESCRIPTION_LIMIT: usize = 60_000;
/// What follows a text that was cut.
const CUT: &str = "\n… (the rest is in Hulahoop)";
const MARKER_START: &str = "<!-- hulahoop-task: ";
const MARKER_END: &str = " -->";

/// The issue text of a task.
pub(in crate::issue_sync) fn sent_body(description: &str, key: &str, task: Uuid) -> String {
    let (kept, cut) = within_limit(description);
    format!("{kept}{cut}\n\n---\nHulahoop task `{key}`\n{MARKER_START}{task}{MARKER_END}")
}

/// The text a comment by `name` is posted with.
pub(in crate::issue_sync) fn sent_comment(body: &str, name: &str) -> String {
    let (kept, cut) = within_limit(body);
    format!("{kept}{cut}\n\n— {name}, via Hulahoop")
}

/// As much of a text as is sent, and what follows it: [`CUT`] when that is not
/// all of it.
fn within_limit(text: &str) -> (&str, &'static str) {
    match text.char_indices().nth(DESCRIPTION_LIMIT) {
        Some((at, _)) => (&text[..at], CUT),
        None => (text, ""),
    }
}

/// The task a body's marker names. The last marker counts: the footer ends the
/// text, and a description may quote another.
pub(in crate::issue_sync) fn marked_task(body: &str) -> Option<Uuid> {
    let (_, after) = body.rsplit_once(MARKER_START)?;
    let (task, _) = after.split_once(MARKER_END)?;
    Uuid::parse_str(task).ok()
}
