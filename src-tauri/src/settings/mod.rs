use crate::audio::DEFAULT_REMOTE_SOURCE;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const DEFAULT_FONT_SIZE: u32 = 18;
pub const MIN_FONT_SIZE: u32 = 12;
pub const MAX_FONT_SIZE: u32 = 36;

pub const DEFAULT_BACKGROUND_OPACITY: f32 = 0.86;
pub const MIN_BACKGROUND_OPACITY: f32 = 0.2;
pub const MAX_BACKGROUND_OPACITY: f32 = 1.0;

pub const MAX_CONTEXT_WORDS: usize = 64;

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn default_archive_dir() -> String {
    match home_dir() {
        Some(home) => home
            .join("Documents")
            .join("TinyCaptions")
            .to_string_lossy()
            .into_owned(),
        None => PathBuf::from("Documents")
            .join("TinyCaptions")
            .to_string_lossy()
            .into_owned(),
    }
}

pub fn expand_archive_dir(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PathBuf::from(default_archive_dir());
    }
    if trimmed == "~" {
        if let Some(home) = home_dir() {
            return home;
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(home) = home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

pub const DEFAULT_SHORTCUT_TOGGLE_SESSION: &str = "CommandOrControl+Shift+L";
pub const DEFAULT_SHORTCUT_TOGGLE_OVERLAY: &str = "CommandOrControl+Shift+H";
pub const DEFAULT_SHORTCUT_TOGGLE_MINI_PILL: &str = "CommandOrControl+Shift+M";
pub const DEFAULT_SHORTCUT_UNLOCK_CLICK_THROUGH: &str = "CommandOrControl+Shift+U";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutSettings {
    pub toggle_session: String,
    pub toggle_overlay: String,
    pub toggle_mini_pill: String,
    pub unlock_click_through: String,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            toggle_session: DEFAULT_SHORTCUT_TOGGLE_SESSION.to_string(),
            toggle_overlay: DEFAULT_SHORTCUT_TOGGLE_OVERLAY.to_string(),
            toggle_mini_pill: DEFAULT_SHORTCUT_TOGGLE_MINI_PILL.to_string(),
            unlock_click_through: DEFAULT_SHORTCUT_UNLOCK_CLICK_THROUGH.to_string(),
        }
    }
}

impl ShortcutSettings {
    pub fn sanitized(mut self) -> Self {
        self.toggle_session = self.toggle_session.trim().to_string();
        self.toggle_overlay = self.toggle_overlay.trim().to_string();
        self.toggle_mini_pill = self.toggle_mini_pill.trim().to_string();
        self.unlock_click_through = self.unlock_click_through.trim().to_string();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ViewMode {
    #[default]
    CompactBar,
    TranscriptSidebar,
    MiniPill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SnapPreset {
    #[default]
    Bottom,
    Top,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SidebarDock {
    Left,
    #[default]
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ViewModeBounds {
    pub compact_bar: Option<WindowBounds>,
    pub transcript_sidebar: Option<WindowBounds>,
    pub mini_pill: Option<WindowBounds>,
}

impl ViewModeBounds {
    pub fn get(&self, mode: ViewMode) -> Option<WindowBounds> {
        match mode {
            ViewMode::CompactBar => self.compact_bar,
            ViewMode::TranscriptSidebar => self.transcript_sidebar,
            ViewMode::MiniPill => self.mini_pill,
        }
    }

    pub fn set(&mut self, mode: ViewMode, bounds: WindowBounds) {
        match mode {
            ViewMode::CompactBar => self.compact_bar = Some(bounds),
            ViewMode::TranscriptSidebar => self.transcript_sidebar = Some(bounds),
            ViewMode::MiniPill => self.mini_pill = Some(bounds),
        }
    }
}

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
    pub view_mode: ViewMode,
    pub snap_preset: SnapPreset,
    pub sidebar_dock: SidebarDock,
    pub hide_from_screen_share: bool,
    pub view_mode_bounds: ViewModeBounds,
    pub archive_dir: String,
    pub save_audio_wav: bool,
    pub shortcuts: ShortcutSettings,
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
            view_mode: ViewMode::CompactBar,
            snap_preset: SnapPreset::Bottom,
            sidebar_dock: SidebarDock::Right,
            hide_from_screen_share: true,
            view_mode_bounds: ViewModeBounds::default(),
            archive_dir: default_archive_dir(),
            save_audio_wav: true,
            shortcuts: ShortcutSettings::default(),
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
        let trimmed_archive = self.archive_dir.trim();
        self.archive_dir = if trimmed_archive.is_empty() {
            default_archive_dir()
        } else {
            trimmed_archive.to_string()
        };
        self.shortcuts = self.shortcuts.sanitized();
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
        static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let sanitized = next.sanitized();
        let parent = self
            .path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        fs::create_dir_all(&parent)
            .map_err(|e| format!("Failed to create settings directory: {e}"))?;
        let json = serde_json::to_string_pretty(&sanitized)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = parent.join(format!(".{file_name}.{}.{}.tmp", std::process::id(), seq));

        if let Err(e) = fs::write(&tmp_path, json) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to write temporary settings file: {e}"));
        }
        if let Err(e) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to atomically replace settings file: {e}"));
        }

        *self.current.lock().unwrap() = sanitized.clone();
        Ok(sanitized)
    }
}
