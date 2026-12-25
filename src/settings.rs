// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! App settings, saved as JSON in ~/.config/phosphor-film/settings.json.
//! Nothing here ever leaves the machine.

use crate::desqueeze::Lens;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "modern" or "system".
    pub look: String,
    /// Height the preview renders at: 540, 720 or 1080.
    pub preview_height: u32,
    /// Prefer graphics card decoders when present.
    pub gpu_decode: bool,
    /// Grade on the GPU (OpenGL). None = decide by testing at startup.
    pub gpu_grade: Option<bool>,
    /// Listen for Phosphor / GGUF commands on the local socket. Off by default.
    pub allow_control: bool,
    /// "My lenses" for anamorphic desqueeze.
    pub lenses: Vec<Lens>,
    pub last_dir: Option<String>,
    pub last_export_dir: Option<String>,
    /// Save a named project by itself while you work.
    pub autosave: bool,
    pub music_dir: Option<String>,
    pub effects_dir: Option<String>,
    pub backgrounds_dir: Option<String>,
    /// Chat model (GGUF) and speech model picked last time.
    pub chat_model: Option<String>,
    pub speech_model: Option<String>,
    pub recent: Vec<String>,
    /// The first-run notice about codecs has been shown.
    pub seen_codec_notice: bool,
    /// The graphics card window has been offered once.
    pub seen_card_advice: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            look: "modern".into(),
            preview_height: 720,
            gpu_decode: true,
            gpu_grade: None,
            allow_control: false,
            lenses: Vec::new(),
            last_dir: None,
            last_export_dir: None,
            autosave: true,
            music_dir: None,
            effects_dir: None,
            backgrounds_dir: None,
            chat_model: None,
            speech_model: None,
            recent: Vec::new(),
            seen_codec_notice: false,
            seen_card_advice: false,
        }
    }
}

pub fn path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-film")
        .join("settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, j);
        }
    }

    pub fn add_recent(&mut self, path: &str) {
        self.recent.retain(|r| r != path);
        self.recent.insert(0, path.to_string());
        self.recent.truncate(8);
    }
}
