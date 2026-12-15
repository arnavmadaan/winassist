//! Risk levels and the confirmation policy.
//!
//! Every tool call is assessed *before* it runs. The policy decides whether the
//! user must approve it. Dangerous calls always need approval; the user can opt
//! into approving every change as well.

use serde::{Deserialize, Serialize};

/// How risky a concrete tool call is. Ordered from least to most risky.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// Read-only: listing, searching, reading.
    Safe,
    /// Changes something but is easy to undo: create a file, set an alarm, open an app.
    Normal,
    /// Hard to undo or able to run arbitrary code: delete, overwrite, kill a
    /// process, run a program with arguments, create a scheduled task.
    Dangerous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmMode {
    /// Ask before dangerous actions only (default).
    #[default]
    DangerousOnly,
    /// Ask before anything that changes the system.
    AllChanges,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default)]
    pub confirm: ConfirmMode,
    /// Tools the user switched off. They are not offered to the model.
    #[serde(default)]
    pub disabled_tools: Vec<String>,
}

impl Policy {
    pub fn needs_confirmation(&self, risk: Risk) -> bool {
        match self.confirm {
            ConfirmMode::DangerousOnly => risk >= Risk::Dangerous,
            ConfirmMode::AllChanges => risk >= Risk::Normal,
        }
    }
    pub fn is_enabled(&self, tool: &str) -> bool {
        !self.disabled_tools.iter().any(|t| t == tool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modes() {
        let p = Policy::default();
        assert!(!p.needs_confirmation(Risk::Normal));
        assert!(p.needs_confirmation(Risk::Dangerous));
        let p = Policy {
            confirm: ConfirmMode::AllChanges,
            ..Default::default()
        };
        assert!(p.needs_confirmation(Risk::Normal));
        assert!(!p.needs_confirmation(Risk::Safe));
    }
}
