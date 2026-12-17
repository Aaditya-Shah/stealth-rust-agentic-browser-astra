//! Page look (favicon, theme colour) of the tabs in the saved session.
//!
//! The storage crate's `SessionTab` keeps only url/title/pinned/group, so restored tabs, which
//! stay asleep until opened, came back without their icons. This sidecar file remembers the
//! favicon and theme colour per tab URL next to `session.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "session-meta.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_color: Option<String>,
}

/// URL -> look. A BTreeMap so the file is stable and comparable.
pub type Looks = BTreeMap<String, PageLook>;

pub struct SessionMeta {
    path: PathBuf,
    saved: Looks,
}

impl SessionMeta {
    pub fn new(profile: &Path) -> SessionMeta {
        SessionMeta { path: profile.join(FILE), saved: Looks::new() }
    }

    /// Reads the file (missing or broken file: nothing remembered).
    pub fn load(&mut self) -> Looks {
        let looks: Looks = std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        self.saved = looks.clone();
        looks
    }

    /// Writes `looks` if it differs from what is on disk (temp file + rename).
    pub fn save(&mut self, looks: Looks) {
        if looks == self.saved {
            return;
        }
        let Ok(json) = serde_json::to_vec(&looks) else { return };
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("json.tmp");
        let ok = std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, &self.path).is_ok();
        if ok {
            self.saved = looks;
        } else {
            crate::debug_log("could not write session-meta.json");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_skip_unchanged() {
        let dir = std::env::temp_dir().join(format!("aster-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut m = SessionMeta::new(&dir);
        assert!(m.load().is_empty());
        let mut looks = Looks::new();
        looks.insert(
            "https://a.example/".into(),
            PageLook { favicon: Some("https://a.example/i.png".into()), theme_color: None },
        );
        m.save(looks.clone());
        let mut again = SessionMeta::new(&dir);
        assert_eq!(again.load(), looks);
        // Unchanged: no write (the file can even be gone).
        std::fs::remove_file(dir.join(FILE)).unwrap();
        again.save(looks);
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
