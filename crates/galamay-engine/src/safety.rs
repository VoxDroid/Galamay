//! The user's safety setting: whether values that look like secrets are
//! masked in the results typed into the chat (section 5, "Masked values").
//!
//! It is read from `safety-settings.json` in the data folder and changed
//! only through [`crate::Engine::set_safety_settings`]; no message from the
//! extension can change it.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The settings file in the data folder.
pub const SAFETY_SETTINGS_FILE: &str = "safety-settings.json";

/// The user's safety settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetySettings {
    /// "Mask values that look like secrets in what the AI reads". On by
    /// default. When off, nothing is masked and no line is added; text that
    /// holds `[masked by Galamay]` is still never written into a file.
    #[serde(default = "yes")]
    pub mask_secrets: bool,
    /// "Show the notes of my folders to the AI at the start of a new chat".
    /// On by default. The notes of the granted folders go once, with the
    /// first instructions of a chat, inside a block marked as the user's
    /// notes (section 6, "Folder notes").
    #[serde(default = "yes")]
    pub notes_in_new_chats: bool,
    /// "Pause the task when the model changes". Off by default. A task that
    /// runs in a chat is paused when the model the page shows changes (only
    /// where the site's adapter reads it).
    #[serde(default)]
    pub pause_on_model_change: bool,
}

fn yes() -> bool {
    true
}

impl Default for SafetySettings {
    fn default() -> Self {
        Self {
            mask_secrets: true,
            notes_in_new_chats: true,
            pause_on_model_change: false,
        }
    }
}

impl SafetySettings {
    /// Reads the settings, or the defaults.
    pub(crate) fn load(dir: &Path) -> SafetySettings {
        std::fs::read(dir.join(SAFETY_SETTINGS_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes the settings: a temporary file, then a rename.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        let tmp = dir.join(format!("{SAFETY_SETTINGS_FILE}.tmp"));
        serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, dir.join(SAFETY_SETTINGS_FILE)))
            .map_err(|e| format!("the safety settings could not be saved ({e})"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn masking_is_on_by_default_and_the_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert!(SafetySettings::load(dir.path()).mask_secrets);
        assert!(!SafetySettings::load(dir.path()).pause_on_model_change);
        SafetySettings {
            mask_secrets: false,
            notes_in_new_chats: false,
            pause_on_model_change: true,
        }
        .save(dir.path())
        .unwrap();
        assert!(!SafetySettings::load(dir.path()).mask_secrets);
        assert!(!SafetySettings::load(dir.path()).notes_in_new_chats);
        assert!(SafetySettings::load(dir.path()).pause_on_model_change);
        std::fs::write(dir.path().join(SAFETY_SETTINGS_FILE), "{}").unwrap();
        assert!(SafetySettings::load(dir.path()).mask_secrets);
        assert!(SafetySettings::load(dir.path()).notes_in_new_chats);
        std::fs::write(dir.path().join(SAFETY_SETTINGS_FILE), "garbage").unwrap();
        assert!(SafetySettings::load(dir.path()).mask_secrets);
    }
}
