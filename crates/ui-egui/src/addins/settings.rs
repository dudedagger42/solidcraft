//! What the user chose for the add-ins, kept in `addins.json` in the settings folder.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// When an add-in's program runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Policy {
    /// Started when its workspace opens, stopped a while after the user leaves it.
    #[default]
    WhenOpen,
    /// Started when its workspace first opens, then kept until SolidCraft closes.
    KeepRunning,
    /// Started with SolidCraft.
    AtStartup,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PerAddin {
    pub enabled: bool,
    /// Listed in the workspace menu.
    pub in_dropdown: bool,
    pub policy: Policy,
}

impl Default for PerAddin {
    fn default() -> Self {
        Self { enabled: true, in_dropdown: true, policy: Policy::WhenOpen }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    /// How long an add-in stays running after the user leaves its workspace.
    pub idle_minutes: u32,
    /// The "Developer add-ins" switch: lets an add-in that was not installed through the installer
    /// run (unpinned, unsigned) and pins it on its first launch. Off by default.
    pub developer_addins: bool,
    pub addins: BTreeMap<String, PerAddin>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { idle_minutes: 5, developer_addins: false, addins: BTreeMap::new() }
    }
}

impl Settings {
    pub(crate) fn of(&self, id: &str) -> PerAddin {
        self.addins.get(id).cloned().unwrap_or_default()
    }

    pub(crate) fn idle(&self) -> Duration {
        Duration::from_secs(u64::from(self.idle_minutes.min(240)) * 60)
    }
}

/// `addins.json` beside the other settings. Tests never read the settings of who runs them.
pub(crate) fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    solidcraft_engine::plugin::user_storage::settings_dir().map(|dir| dir.join("addins.json"))
}

/// The settings, or the defaults (Developer add-ins off) where the file is missing or unreadable.
pub(crate) fn load(path: Option<&Path>) -> Settings {
    let Some(path) = path else { return Settings::default() };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => {
            log::warn!("add-ins: {} was not read: {e}", path.display());
            return Settings::default();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        log::warn!("add-ins: {} was not read: {e}", path.display());
        Settings::default()
    })
}
