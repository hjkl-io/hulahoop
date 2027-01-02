//! The memory hub's milestones, numbered from 1. No two share a title.

use super::memory::{refusal, MemoryHub};
use super::memory_issues::Issues;
use crate::hub::HubMilestone;
use anyhow::Result;

impl Issues {
    /// Whether a milestone other than `except` holds the title.
    fn title_is_held(&self, title: &str, except: Option<i64>) -> bool {
        self.milestones
            .iter()
            .any(|held| held.title == title && Some(held.number) != except)
    }

    /// Opens a milestone, or answers `None` when its title is held.
    fn open_milestone(&mut self, title: &str) -> Option<HubMilestone> {
        if self.title_is_held(title, None) {
            return None;
        }
        self.last_milestone += 1;
        let number = self.last_milestone;
        let milestone = HubMilestone {
            number,
            title: title.into(),
            url: format!("memory://acme/widgets/milestone/{number}"),
            state: "open".into(),
        };
        self.milestones.push(milestone.clone());
        Some(milestone)
    }
}

impl MemoryHub {
    /// Opens a milestone and answers its number.
    pub(crate) fn file_milestone(&self, title: &str) -> i64 {
        let opened = self.held_issues().open_milestone(title);
        opened.expect("the title is held").number
    }

    /// Closes a milestone.
    pub(crate) fn close_milestone(&self, number: i64) {
        let mut held = self.held_issues();
        let milestone = held.milestones.iter_mut().find(|m| m.number == number);
        milestone.expect("no such milestone").state = "closed".into();
    }

    /// Deletes a milestone no issue is in, which frees its title.
    pub(crate) fn delete_milestone(&self, number: i64) {
        let mut held = self.held_issues();
        held.milestones.retain(|held| held.number != number);
    }

    /// From now on a milestone cannot be opened with this title. Every other
    /// write goes through.
    pub(crate) fn refuse_milestone_titled(&self, title: &str) {
        self.held_issues().refused_milestones.push(title.into());
    }

    /// Every milestone the hub holds, in number order.
    pub(crate) fn hub_milestones(&self) -> Vec<HubMilestone> {
        self.held_issues().milestones.clone()
    }

    pub(super) fn milestones(&self) -> Result<Vec<HubMilestone>> {
        self.asked("milestones")?;
        Ok(self.hub_milestones())
    }

    pub(super) fn create_milestone(&self, title: &str) -> Result<HubMilestone> {
        self.written("create_milestone")?;
        let mut held = self.held_issues();
        let refused = held.refused_milestones.iter().any(|held| held == title);
        let opened = (!refused).then(|| held.open_milestone(title)).flatten();
        opened.ok_or_else(|| refusal("create_milestone", 422, "Validation Failed"))
    }

    pub(super) fn rename_milestone(&self, number: i64, title: &str) -> Result<HubMilestone> {
        self.written("rename_milestone")?;
        let mut held = self.held_issues();
        let taken = held.title_is_held(title, Some(number));
        let milestone = held
            .milestones
            .iter_mut()
            .find(|milestone| milestone.number == number)
            .ok_or_else(|| refusal("rename_milestone", 404, "Not Found"))?;
        if taken {
            return Err(refusal("rename_milestone", 422, "Validation Failed"));
        }
        milestone.title = title.into();
        Ok(milestone.clone())
    }
}
