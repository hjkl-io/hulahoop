//! The words a sync mode is read from, and the ones refused.

use crate::issue_sync::IssueSync;

#[test]
fn each_mode_is_read_from_the_word_it_is_stored_as() {
    for mode in [IssueSync::Off, IssueSync::TwoWay, IssueSync::Inbound] {
        assert_eq!(IssueSync::parse(mode.as_str()).unwrap(), mode);
    }
}

#[test]
fn an_unknown_word_is_refused_with_the_words_there_are() {
    let refusal = |word: &str| IssueSync::parse(word).unwrap_err().to_string();
    for word in ["both", "Two_way", "two-way", "Off", " inbound", ""] {
        assert_eq!(
            refusal(word),
            format!("`{word}` is not a sync mode: off, two_way or inbound.")
        );
    }
}

#[test]
fn every_mode_is_read_back_from_its_column() {
    for (word, mode) in [
        ("off", IssueSync::Off),
        ("inbound", IssueSync::Inbound),
        ("two_way", IssueSync::TwoWay),
    ] {
        assert_eq!(mode.as_str(), word);
        assert_eq!(IssueSync::stored(word).unwrap(), mode);
    }
    for word in ["both", "Two_way", ""] {
        assert_eq!(
            IssueSync::stored(word).unwrap_err().to_string(),
            format!("`{word}` is not a stored sync mode.")
        );
    }
}
