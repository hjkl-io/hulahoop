//! The sync modes a repository can have, and the words they are stored as.

use anyhow::{bail, Result};

/// How a repository's issues on its hub and Hulahoop's tasks follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueSync {
    /// Neither follows the other.
    Off,
    /// New issues become tasks; nothing goes back to the hub.
    Inbound,
    /// As Inbound, and tasks in a milestone are also published as issues.
    TwoWay,
}

impl IssueSync {
    /// The word it is stored and shown as.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Inbound => "inbound",
            Self::TwoWay => "two_way",
        }
    }

    /// The mode a person names, exactly as [`Self::as_str`] writes it. Two-way
    /// cannot be chosen yet; the column is read with [`Self::stored`].
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "off" => Ok(Self::Off),
            "inbound" => Ok(Self::Inbound),
            "two_way" => bail!("Two-way sync is not available yet."),
            other => bail!("`{other}` is not a sync mode: off or inbound."),
        }
    }

    /// The mode the column holds, which is any of them.
    pub fn stored(text: &str) -> Result<Self> {
        match text {
            "off" => Ok(Self::Off),
            "inbound" => Ok(Self::Inbound),
            "two_way" => Ok(Self::TwoWay),
            other => bail!("`{other}` is not a stored sync mode."),
        }
    }
}
