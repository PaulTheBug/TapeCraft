//! Persisted app state: preferences, last printer, recent labels, current draft.

use crate::label::Label;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const HISTORY_LEN: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    /// Repeats each column, making labels longer and bolder (1 = native 200 dpi).
    pub stretch: u8,
    pub scan_seconds: u8,
    /// Only accept printers whose MAC is in an Espressif block.
    pub ensure_mac: bool,
    /// Whether the advanced design options are unfolded.
    pub advanced: bool,
    pub printer: Option<SavedPrinter>,
    pub history: Vec<Label>,
    pub favorites: Vec<Favorite>,
    pub draft: Label,
}

/// A label the user saved for reuse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    pub name: String,
    pub label: Label,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPrinter {
    pub address: String,
    pub name: String,
}

impl Default for Stored {
    fn default() -> Self {
        Self { stretch: 2, scan_seconds: 5, ensure_mac: false, advanced: false, printer: None, history: Vec::new(), favorites: Vec::new(), draft: Label::default() }
    }
}

fn path() -> Option<PathBuf> {
    directories::ProjectDirs::from("app", "TapeCraft", "TapeCraft").map(|d| d.config_dir().join("state.json"))
}

impl Stored {
    pub fn load() -> Self {
        let Some(path) = path() else { return Self::default() };
        let Ok(text) = std::fs::read_to_string(&path) else { return Self::default() };
        let mut stored: Self = serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("ignoring unreadable {}: {e}", path.display());
            Self::default()
        });
        stored.stretch = stored.stretch.clamp(1, 4);
        stored.scan_seconds = stored.scan_seconds.clamp(2, 30);
        stored.history.truncate(HISTORY_LEN);
        stored.draft.padding = stored.draft.padding.min(crate::label::MAX_PADDING);
        stored
    }

    /// Writes atomically so a crash mid-save never corrupts the previous state.
    pub fn save(&self) {
        let Some(path) = path() else { return };
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(path.parent().expect("config dir"))?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
            std::fs::rename(tmp, &path)
        })();
        if let Err(e) = result {
            eprintln!("could not save settings: {e}");
        }
    }
}
