//! The sync modes a repository can have, and the words they are stored as.

use anyhow::{bail, Result};

/// How a repository's issues on its hub and Hulahoop's tasks follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueSync {
    /// Neither follows the other.
    Off,
    /// New issues become tasks; nothing goes back to the hub.
    Inbound,
}

impl IssueSync {
    /// The word it is stored and shown as.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Inbound => "inbound",
        }
    }

    /// The mode `text` names, exactly as [`Self::as_str`] writes it.
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "off" => Ok(Self::Off),
            "inbound" => Ok(Self::Inbound),
            "two_way" => bail!("Two-way sync is not available yet."),
            other => bail!("`{other}` is not a sync mode: off or inbound."),
        }
    }
}
