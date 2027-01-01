use crate::settings::ShortcutSettings;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    ToggleSession,
    ToggleOverlay,
    ToggleMiniPill,
    UnlockClickThrough,
}

impl ShortcutAction {
    pub const ALL: [ShortcutAction; 4] = [
        ShortcutAction::ToggleSession,
        ShortcutAction::ToggleOverlay,
        ShortcutAction::ToggleMiniPill,
        ShortcutAction::UnlockClickThrough,
    ];

    fn binding_mut(self, settings: &mut ShortcutSettings) -> &mut String {
        match self {
            ShortcutAction::ToggleSession => &mut settings.toggle_session,
            ShortcutAction::ToggleOverlay => &mut settings.toggle_overlay,
            ShortcutAction::ToggleMiniPill => &mut settings.toggle_mini_pill,
            ShortcutAction::UnlockClickThrough => &mut settings.unlock_click_through,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ShortcutAction::ToggleSession => "Start/Stop Session",
            ShortcutAction::ToggleOverlay => "Show/Hide Caption Overlay",
            ShortcutAction::ToggleMiniPill => "Toggle Mini Pill",
            ShortcutAction::UnlockClickThrough => "Unlock Click-Through",
        }
    }
}

pub trait ShortcutRegistrar: Send + Sync {
    fn register(&self, shortcut: &str) -> Result<(), String>;
    fn unregister(&self, shortcut: &str) -> Result<(), String>;
}

pub struct TauriShortcutRegistrar<'a> {
    app: &'a AppHandle,
}

impl<'a> TauriShortcutRegistrar<'a> {
    pub fn new(app: &'a AppHandle) -> Self {
        Self { app }
    }
}

impl ShortcutRegistrar for TauriShortcutRegistrar<'_> {
    fn register(&self, shortcut: &str) -> Result<(), String> {
        self.app
            .global_shortcut()
            .register(shortcut)
            .map_err(|e| e.to_string())
    }

    fn unregister(&self, shortcut: &str) -> Result<(), String> {
        self.app
            .global_shortcut()
            .unregister(shortcut)
            .map_err(|e| e.to_string())
    }
}

pub fn normalize_shortcut(raw: &str) -> String {
    raw.split('+')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "cmdorctrl" | "commandorcontrol" | "⌘" => {
                "CommandOrControl".to_string()
            }
            "ctrl" | "control" => "Control".to_string(),
            "shift" | "⇧" => "Shift".to_string(),
            "alt" | "option" | "opt" | "⌥" => "Alt".to_string(),
            "super" | "meta" => "Super".to_string(),
            _ => {
                if part.len() == 1 {
                    part.to_ascii_uppercase()
                } else {
                    part.to_string()
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn validate_single_shortcut(
    action: ShortcutAction,
    raw: &str,
) -> Result<(String, Shortcut), String> {
    let normalized = normalize_shortcut(raw);
    if normalized.is_empty() {
        return Err(format!("{} shortcut cannot be empty.", action.label()));
    }
    let parsed = Shortcut::from_str(&normalized).map_err(|e| {
        format!(
            "Invalid {} shortcut \"{}\": {}",
            action.label(),
            normalized,
            e
        )
    })?;
    if parsed.mods.is_empty() {
        return Err(format!(
            "{} shortcut \"{}\" must include at least one modifier key (e.g. Cmd, Ctrl, Shift, or Alt).",
            action.label(),
            normalized
        ));
    }
    Ok((normalized, parsed))
}

struct RegisteredBinding {
    action: ShortcutAction,
    canonical: String,
    parsed: Shortcut,
}

#[derive(Default)]
pub struct ShortcutManager {
    bindings: Mutex<Vec<RegisteredBinding>>,
}

impl ShortcutManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_shortcuts(
        &self,
        registrar: &dyn ShortcutRegistrar,
        next: &ShortcutSettings,
    ) -> Result<ShortcutSettings, String> {
        let mut normalized = next.clone();
        let mut validated = Vec::with_capacity(ShortcutAction::ALL.len());
        let mut seen: HashMap<Shortcut, ShortcutAction> = HashMap::new();

        for action in ShortcutAction::ALL {
            let binding = action.binding_mut(&mut normalized);
            let (canonical, parsed) = validate_single_shortcut(action, binding)?;
            binding.clone_from(&canonical);
            if let Some(other) = seen.insert(parsed, action) {
                return Err(format!(
                    "Shortcut conflict: \"{}\" is assigned to both {} and {}.",
                    canonical,
                    other.label(),
                    action.label()
                ));
            }
            validated.push(RegisteredBinding {
                action,
                canonical,
                parsed,
            });
        }

        let mut guard = self.bindings.lock().unwrap();
        let previous: Vec<(ShortcutAction, String, Shortcut)> = guard
            .iter()
            .map(|b| (b.action, b.canonical.clone(), b.parsed))
            .collect();

        // Unregister existing bindings before registering the new set
        for (_, prev_str, _) in &previous {
            let _ = registrar.unregister(prev_str);
        }

        let mut registered_now: Vec<String> = Vec::with_capacity(validated.len());
        for binding in &validated {
            if let Err(err) = registrar.register(&binding.canonical) {
                // Roll back any shortcuts registered in this batch
                for added in &registered_now {
                    let _ = registrar.unregister(added);
                }
                // Restore previous bindings so existing shortcuts stay working
                for (_, prev_str, _) in &previous {
                    let _ = registrar.register(prev_str);
                }
                return Err(format!(
                    "Could not register {} shortcut ({}): {}",
                    binding.action.label(),
                    binding.canonical,
                    err
                ));
            }
            registered_now.push(binding.canonical.clone());
        }

        *guard = validated;
        Ok(normalized)
    }

    pub fn action_for_shortcut(&self, shortcut: &Shortcut) -> Option<ShortcutAction> {
        let guard = self.bindings.lock().unwrap();
        guard
            .iter()
            .find(|b| &b.parsed == shortcut)
            .map(|b| b.action)
    }

    pub fn action_for_shortcut_str(&self, raw: &str) -> Option<ShortcutAction> {
        let normalized = normalize_shortcut(raw);
        let parsed = Shortcut::from_str(&normalized).ok()?;
        self.action_for_shortcut(&parsed)
    }
}
