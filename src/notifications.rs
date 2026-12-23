use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Preferences {
    pub started: bool,
    pub completed: bool,
    pub failed: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            started: false,
            completed: false,
            failed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub enum NotificationKind {
    Started,
    Completed,
    Failed,
}

impl Preferences {
    fn path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("Configuration directory unavailable.")?
            .join("AnimeThemes Encoder")
            .join("notifications.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(self) -> Result<()> {
        let path = Self::path()?;
        let directory = path.parent().context("Invalid configuration directory.")?;
        std::fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&serde_json::to_vec_pretty(&self)?)?;
        file.persist(path)?;
        Ok(())
    }

    pub fn notify(self, kind: NotificationKind, name: &str) {
        let (enabled, status) = match kind {
            NotificationKind::Started => (self.started, "started"),
            NotificationKind::Completed => (self.completed, "completed"),
            NotificationKind::Failed => (self.failed, "failed"),
        };
        if enabled {
            let body = format!("{name} {status}.");
            std::thread::spawn(move || {
                let _ = notify_rust::Notification::new()
                    .summary("AnimeThemes Encoder")
                    .body(&body)
                    .show();
            });
        }
    }
}
