//! The text an issue is sent with, and the marker read back from it.

use crate::issue_sync::publish::body::{marked_task, sent_body, sent_comment};
use uuid::{uuid, Uuid};

const TASK: Uuid = uuid!("01a2d2b0-8519-7525-85a1-feb1ee2b22c4");
const FOOTER: &str = "\n\n---\nHulahoop task `HUL-123`\n<!-- hulahoop-task: 01a2d2b0-8519-7525-85a1-feb1ee2b22c4 -->";

#[test]
fn the_description_is_followed_by_the_footer() {
    for description in ["Badly.", "", "Ends in a line\n"] {
        assert_eq!(
            sent_body(description, "HUL-123", TASK),
            format!("{description}{FOOTER}")
        );
    }
}

/// Counted in characters: each of these is two bytes.
#[test]
fn a_description_is_cut_past_sixty_thousand_characters() {
    let whole = "é".repeat(60_000);
    assert_eq!(
        sent_body(&whole, "HUL-123", TASK),
        format!("{whole}{FOOTER}")
    );
    let longer = format!("{whole}ü");
    let cut = sent_body(&longer, "HUL-123", TASK);
    assert!(
        cut == format!("{whole}\n… (the rest is in Hulahoop){FOOTER}"),
        "ends in {:?}",
        cut.chars().skip(59_998).collect::<String>()
    );
    assert_eq!(marked_task(&cut), Some(TASK));
}

#[test]
fn the_marker_names_the_task() {
    assert_eq!(
        marked_task(&sent_body("Badly.", "HUL-123", TASK)),
        Some(TASK)
    );
    for body in [
        "",
        "Hulahoop task `HUL-123`",
        "<!-- hulahoop-task: HUL-123 -->",
        "<!-- hulahoop-task: 01a2d2b0-8519-7525-85a1-feb1ee2b22c4",
    ] {
        assert_eq!(marked_task(body), None, "{body}");
    }
}

#[test]
fn the_last_marker_wins_over_one_quoted_in_the_description() {
    let quoted = format!("See <!-- hulahoop-task: {} -->", Uuid::now_v7());
    assert_eq!(
        marked_task(&sent_body(&quoted, "HUL-123", TASK)),
        Some(TASK)
    );
}

#[test]
fn a_comment_is_followed_by_who_wrote_it() {
    assert_eq!(
        sent_comment("Thanks, @octocat.\n\nFixed.", "Ada"),
        "Thanks, @octocat.\n\nFixed.\n\n— Ada, via Hulahoop"
    );
}

/// Counted in characters, as a description is.
#[test]
fn a_comment_is_cut_past_sixty_thousand_characters_and_keeps_its_name_line() {
    let whole = "é".repeat(60_000);
    let sent = sent_comment(&whole, "Ada");
    assert!(sent == format!("{whole}\n\n— Ada, via Hulahoop"));
    let cut = sent_comment(&format!("{whole}ü"), "Ada");
    assert!(
        cut == format!("{whole}\n… (the rest is in Hulahoop)\n\n— Ada, via Hulahoop"),
        "ends in {:?}",
        cut.chars().skip(59_998).collect::<String>()
    );
}
