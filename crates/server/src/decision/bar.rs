//! How sure the decision model must be before Hulahoop acts on its reading.

use anyhow::{bail, Result};

/// The probability an answer must reach to be acted on, or shown as a
/// suggestion: one bar for every question, set by a person on the connection
/// that serves the model. Below it, Hulahoop goes on as if no decision model
/// were connected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar(f64);

impl Bar {
    /// The bar of a connection nobody set one on. At 0.7 a turn was stopped
    /// ten times in a week and a person passed all ten. No bar separates a
    /// right stop from a wrong one, so what keeps a caveat from stopping a
    /// turn is which answers stop ([`super::reads_as_stop`]).
    pub const DEFAULT: Bar = Bar(0.8);
    /// The lowest bar. Under it a yes-or-no answer always clears, because it
    /// is read as its likelier side.
    pub const MIN: f64 = 0.5;
    /// The highest bar. At 1 nothing would ever be acted on, which is what
    /// disconnecting the model is for.
    pub const MAX: f64 = 0.99;

    /// The bar a person gave, kept to two decimals; refused outside the
    /// range.
    pub fn new(given: f64) -> Result<Bar> {
        let bar = (given * 100.0).round() / 100.0;
        if !(Self::MIN..=Self::MAX).contains(&bar) {
            bail!(
                "how sure the decision model must be is a number from {:.2} to {:.2}; {given} is outside it",
                Self::MIN,
                Self::MAX
            );
        }
        Ok(Bar(bar))
    }

    /// The bar a connection holds: the default when none was set, or when
    /// what is stored is not a bar.
    pub fn stored(value: Option<f64>) -> Bar {
        value
            .and_then(|value| Self::new(value).ok())
            .unwrap_or(Self::DEFAULT)
    }

    /// The bar as a probability.
    pub fn value(self) -> f64 {
        self.0
    }

    /// Whether an answer this probable is sure enough to act on.
    pub fn clears(self, probability: f64) -> bool {
        probability >= self.0
    }
}

#[cfg(test)]
mod tests;
