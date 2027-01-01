use crate::audio::DEFAULT_REMOTE_SOURCE;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

pub const DEFAULT_FONT_SIZE: u32 = 18;
pub const MIN_FONT_SIZE: u32 = 12;
pub const MAX_FONT_SIZE: u32 = 36;

pub const DEFAULT_BACKGROUND_OPACITY: f32 = 0.86;
pub const MIN_BACKGROUND_OPACITY: f32 = 0.2;
pub const MAX_BACKGROUND_OPACITY: f32 = 1.0;

pub const MAX_CONTEXT_WORDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub remote_source: String,
    pub local_source_enabled: bool,
    pub local_source: Option<String>,
    pub show_you_in_compact_bar: bool,
    pub context_words: Vec<String>,
    pub font_size: u32,
    pub background_opacity: f32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            remote_source: DEFAULT_REMOTE_SOURCE.to_string(),
            local_source_enabled: false,
            local_source: None,
            show_you_in_compact_bar: true,
            context_words: Vec::new(),
            font_size: DEFAULT_FONT_SIZE,
            background_opacity: DEFAULT_BACKGROUND_OPACITY,
        }
    }
}

impl AppSettings {
    pub fn sanitized(mut self) -> Self {
        let trimmed_remote = self.remote_source.trim();
        self.remote_source = if trimmed_remote.is_empty() {
            DEFAULT_REMOTE_SOURCE.to_string()
        } else {
            trimmed_remote.to_string()
        };

        self.local_source = self
            .local_source
            .and_then(|s| {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            });

        self.context_words = sanitize_context_words(&self.context_words);
        self.font_size = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.background_opacity = if self.background_opacity.is_finite() {
            self.background_opacity
                .clamp(MIN_BACKGROUND_OPACITY, MAX_BACKGROUND_OPACITY)
        } else {
            DEFAULT_BACKGROUND_OPACITY
        };
        self
    }
}

pub fn sanitize_context_words(words: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in words {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
            if out.len() >= MAX_CONTEXT_WORDS {
                break;
            }
        }
    }
    out
}

pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<AppSettings>,
}

impl SettingsStore {
    pub fn load_or_default(path: PathBuf) -> Self {
        let loaded = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
            .map(AppSettings::sanitized)
            .unwrap_or_default();

        Self {
            path,
            current: Mutex::new(loaded),
        }
    }

    pub fn get(&self) -> AppSettings {
        self.current.lock().unwrap().clone()
    }

    pub fn update(&self, next: AppSettings) -> Result<AppSettings, String> {
        let sanitized = next.sanitized();
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create settings directory: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&sanitized)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        fs::write(&self.path, json)
            .map_err(|e| format!("Failed to write settings file: {e}"))?;

        *self.current.lock().unwrap() = sanitized.clone();
        Ok(sanitized)
    }
}
