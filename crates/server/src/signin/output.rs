//! What Pi printed: decoding it, removing escape sequences, and reading the
//! link, the device code and the prompt out of it.

use super::SignIn;
use std::str;

/// Output kept from Pi: the most recent this many bytes, enough for a link, a
/// code and a closing error however long a spinner ran before them.
pub(super) const OUTPUT_LIMIT: usize = 64 * 1024;
/// An escape sequence or character still arriving is held back at most this
/// long before it is decoded as it stands.
const PENDING_LIMIT: usize = 4096;

/// What Pi printed, with escape sequences removed, and what it has said so far.
#[derive(Default)]
pub(super) struct Output {
    /// Bytes read but not decoded yet: a character or an escape sequence the
    /// last read cut in half, completed by the next one.
    pending: Vec<u8>,
    /// The most recent [`OUTPUT_LIMIT`] bytes of decoded text.
    pub(super) text: String,
    /// Where the text stood when a code was last passed: a new prompt after it
    /// means the code was not accepted.
    code_mark: usize,
    codes: Vec<String>,
}

/// What one read taught us about the sign-in.
pub(super) struct Parsed {
    pub(super) url: Option<String>,
    pub(super) user_code: Option<String>,
    pub(super) needs_code: bool,
}

impl Parsed {
    pub(super) fn apply(&self, view: &mut SignIn) {
        if view.is_finished() {
            return;
        }
        if view.url.is_none() {
            view.url = self.url.clone();
        }
        if view.user_code.is_none() {
            view.user_code = self.user_code.clone();
        }
        view.needs_code = self.needs_code;
        if view.url.is_some() || view.user_code.is_some() {
            view.state = "waiting".into();
        }
    }
}

impl Output {
    pub(super) fn push(&mut self, bytes: &[u8]) -> Parsed {
        self.pending.extend_from_slice(bytes);
        let complete = decode_complete(&mut self.pending);
        self.text.push_str(&strip_ansi(&complete));
        self.keep_tail();
        Parsed {
            url: first_url(&self.text),
            user_code: user_code(&self.text),
            needs_code: self.text[self.code_mark..].contains("Paste the code"),
        }
    }

    /// Drop the oldest text past [`OUTPUT_LIMIT`]: a spinner that ran for ten
    /// minutes must not crowd out the prompt or the error that follow it.
    fn keep_tail(&mut self) {
        if self.text.len() <= OUTPUT_LIMIT {
            return;
        }
        let mut cut = self.text.len() - OUTPUT_LIMIT;
        while !self.text.is_char_boundary(cut) {
            cut += 1;
        }
        self.text.drain(..cut);
        self.code_mark = self.code_mark.saturating_sub(cut);
    }

    pub(super) fn submitted(&mut self, code: &str) {
        self.code_mark = self.text.len();
        self.codes.push(code.to_string());
    }

    /// Pi's last words, cleaned of anything that could be a secret: lines that
    /// name tokens and the codes the person pasted, which the terminal echoed.
    pub(super) fn failure(&self) -> String {
        let line = self
            .text
            .lines()
            .rev()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .find(|line| {
                let lower = line.to_lowercase();
                !lower.contains("access")
                    && !lower.contains("refresh")
                    && !lower.contains("token")
                    && !self.codes.iter().any(|code| line.contains(code.as_str()))
            });
        match line {
            Some(line) => line.chars().take(200).collect(),
            None => "Sign-in failed".into(),
        }
    }
}

/// The text of every complete character and escape sequence in `pending`,
/// leaving there what a later read will complete. Invalid bytes decode as
/// U+FFFD; anything held back longer than [`PENDING_LIMIT`] is decoded as is.
fn decode_complete(pending: &mut Vec<u8>) -> String {
    let mut text = String::new();
    let mut rest: &[u8] = pending;
    loop {
        match str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                rest = &[];
                break;
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                text.push_str(str::from_utf8(valid).unwrap_or_default());
                match error.error_len() {
                    Some(length) => {
                        text.push('\u{fffd}');
                        rest = &after[length..];
                    }
                    // A character cut off at the end of the read.
                    None => {
                        rest = after;
                        break;
                    }
                }
            }
        }
    }
    let mut held = text.split_off(incomplete_escape(&text)).into_bytes();
    held.extend_from_slice(rest);
    if held.len() > PENDING_LIMIT {
        text.push_str(&String::from_utf8_lossy(&held));
        held.clear();
    }
    *pending = held;
    text
}

/// Where an escape sequence the text ends inside of begins, or the text's
/// length when it ends on a complete one.
fn incomplete_escape(text: &str) -> usize {
    let Some(start) = text.rfind('\u{1b}') else {
        return text.len();
    };
    let mut sequence = text[start + 1..].chars();
    let complete = match sequence.next() {
        None => false,
        Some('[') => sequence.any(|c| ('@'..='~').contains(&c)),
        Some(']') => sequence.any(|c| c == '\u{7}'),
        Some(_) => true,
    };
    if complete {
        text.len()
    } else {
        start
    }
}

/// Terminal output without its escape sequences and carriage returns.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters, then one final byte in @..~.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// The first `https://` link in the text, once whitespace after it shows it
/// is whole: a link a read cut short is not a link yet.
fn first_url(text: &str) -> Option<String> {
    let start = text.find("https://")?;
    let rest = &text[start..];
    let end = rest.find(char::is_whitespace)?;
    Some(rest[..end].trim_end_matches(['.', ',', ')']).to_string())
}

/// The code after `enter code:`, as a device flow prints it, once whitespace
/// after it shows it is whole.
fn user_code(text: &str) -> Option<String> {
    const MARK: &str = "enter code:";
    let start = text.to_ascii_lowercase().find(MARK)? + MARK.len();
    let rest = text[start..].trim_start();
    let end = rest.find(char::is_whitespace)?;
    Some(rest[..end].trim_end_matches(['.', ',']).to_string()).filter(|code| !code.is_empty())
}
