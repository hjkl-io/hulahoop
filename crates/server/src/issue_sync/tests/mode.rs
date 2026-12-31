//! The words a sync mode is read from, and the ones refused.

use crate::issue_sync::IssueSync;

#[test]
fn each_mode_is_read_from_the_word_it_is_stored_as() {
    for mode in [IssueSync::Off, IssueSync::Inbound] {
        assert_eq!(IssueSync::parse(mode.as_str()).unwrap(), mode);
    }
}

#[test]
fn two_way_and_unknown_words_each_have_their_own_refusal() {
    let refusal = |word: &str| IssueSync::parse(word).unwrap_err().to_string();
    assert_eq!(refusal("two_way"), "Two-way sync is not available yet.");
    for word in ["both", "Off", " inbound", ""] {
        assert_eq!(
            refusal(word),
            format!("`{word}` is not a sync mode: off or inbound.")
        );
    }
}
