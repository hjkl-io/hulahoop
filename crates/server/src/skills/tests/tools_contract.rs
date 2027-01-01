//! A run ends its turn through Hulahoop's tools. The texts sent in every
//! prompt name the tools and none of the text markers, which nothing reads any
//! more.

use super::{CONTRACT, NO_REPOSITORY, TOOLS_SKILL};
use crate::db;

const MARKERS: [&str; 4] = [
    "HULAHOOP_VERDICT",
    "HULAHOOP_QUESTION",
    "HULAHOOP_COMMIT",
    "HULAHOOP_MEMORY",
];

#[test]
fn the_run_contract_ends_a_turn_through_the_tools() {
    for tool in ["record_verdict", "ask_question", "name_commit", "save_note"] {
        assert!(CONTRACT.contains(tool), "the contract does not name {tool}");
    }
    for marker in MARKERS {
        assert!(
            !CONTRACT.contains(marker),
            "the contract still names {marker}"
        );
    }
    let lower = CONTRACT.to_lowercase();
    for phrase in ["verdict line", "question line", "read by a program"] {
        assert!(
            !lower.contains(phrase),
            "the contract still says {phrase:?}"
        );
    }
    // Where the tools come from, and what to do without them.
    assert!(
        CONTRACT.contains("`hulahoop`"),
        "names the MCP server and skill"
    );
    assert!(
        lower.contains("only from tool calls"),
        "says turn results are read only from tool calls"
    );
}

#[test]
fn the_no_repository_text_ends_through_the_tools() {
    for marker in MARKERS {
        assert!(
            !NO_REPOSITORY.contains(marker),
            "NO_REPOSITORY names {marker}"
        );
    }
    assert!(
        NO_REPOSITORY.contains("End the turn through the tools"),
        "NO_REPOSITORY does not say how the turn ends: {NO_REPOSITORY}"
    );
}

/// The skill is a word-for-word copy of `skills/hulahoop/SKILL.md` in
/// `hjkl-io/hulahoop-extensions` at commit
/// b6d9d2d4413d3533c4b52d4f97730b8cdca30542. A change upstream is copied
/// here byte for byte, and this hash with it.
#[test]
fn the_tools_skill_is_the_upstream_copy() {
    assert_eq!(
        db::sha256_hex(TOOLS_SKILL.as_bytes()),
        "b84985fee3eca69e8f175512a8bb0b542005f8378f61fcd534b41aeba153e8c5"
    );
    assert_eq!(TOOLS_SKILL.len(), 9146);
    assert!(TOOLS_SKILL.starts_with("---\nname: hulahoop\n"));
}
