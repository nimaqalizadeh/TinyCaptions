use crate::settings::ViewMode;
use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuItem, MenuItemBuilder};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Wry};

pub const TRAY_ID: &str = "tinycaptions-tray";
pub const TRAY_TOGGLE_SESSION: &str = "tray_toggle_session";
pub const TRAY_TOGGLE_OVERLAY: &str = "tray_toggle_overlay";
pub const TRAY_VIEW_COMPACT_BAR: &str = "tray_view_compact_bar";
pub const TRAY_VIEW_TRANSCRIPT_SIDEBAR: &str = "tray_view_transcript_sidebar";
pub const TRAY_VIEW_MINI_PILL: &str = "tray_view_mini_pill";
pub const TRAY_UNLOCK_CLICK_THROUGH: &str = "tray_unlock_click_through";
pub const TRAY_OPEN_SETTINGS: &str = "tray_open_settings";
pub const TRAY_QUIT: &str = "tray_quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayState {
    pub is_listening: bool,
    pub overlay_visible: bool,
    pub view_mode: ViewMode,
    pub click_through: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuSnapshot {
    pub session_label: &'static str,
    pub overlay_label: &'static str,
    pub tooltip: &'static str,
    pub title_indicator: &'static str,
    pub unlock_enabled: bool,
    pub active_view_mode: ViewMode,
}

impl TrayMenuSnapshot {
    pub fn from_state(state: TrayState) -> Self {
        Self {
            session_label: if state.is_listening {
                "Stop Session"
            } else {
                "Start Session"
            },
            overlay_label: if state.overlay_visible {
                "Hide Caption Overlay"
            } else {
                "Show Caption Overlay"
            },
            tooltip: if state.is_listening {
                "TinyCaptions — Listening"
            } else {
                "TinyCaptions — Idle"
            },
            title_indicator: if state.is_listening { "●" } else { "" },
            unlock_enabled: state.click_through,
            active_view_mode: state.view_mode,
        }
    }
}

pub struct TrayController {
    tray: TrayIcon<Wry>,
    toggle_session_item: MenuItem<Wry>,
    toggle_overlay_item: MenuItem<Wry>,
    compact_bar_item: CheckMenuItem<Wry>,
    transcript_sidebar_item: CheckMenuItem<Wry>,
    mini_pill_item: CheckMenuItem<Wry>,
    unlock_click_through_item: MenuItem<Wry>,
}

impl TrayController {
    pub fn create<F>(
        app: &AppHandle,
        initial_view_mode: ViewMode,
        on_menu_action: F,
    ) -> Result<Self, String>
    where
        F: Fn(&AppHandle, &str) + Send + Sync + 'static,
    {
        let initial = TrayMenuSnapshot::from_state(TrayState {
            is_listening: false,
            overlay_visible: true,
            view_mode: initial_view_mode,
            click_through: false,
        });

        let toggle_session_item =
            MenuItemBuilder::with_id(TRAY_TOGGLE_SESSION, initial.session_label)
                .build(app)
                .map_err(|e| format!("Failed to build Start/Stop tray item: {e}"))?;
        let toggle_overlay_item =
            MenuItemBuilder::with_id(TRAY_TOGGLE_OVERLAY, initial.overlay_label)
                .build(app)
                .map_err(|e| format!("Failed to build Show/Hide tray item: {e}"))?;

        let compact_bar_item = CheckMenuItemBuilder::with_id(TRAY_VIEW_COMPACT_BAR, "Compact Bar")
            .checked(initial_view_mode == ViewMode::CompactBar)
            .build(app)
            .map_err(|e| format!("Failed to build Compact Bar tray item: {e}"))?;
        let transcript_sidebar_item =
            CheckMenuItemBuilder::with_id(TRAY_VIEW_TRANSCRIPT_SIDEBAR, "Transcript Sidebar")
                .checked(initial_view_mode == ViewMode::TranscriptSidebar)
                .build(app)
                .map_err(|e| format!("Failed to build Transcript Sidebar tray item: {e}"))?;
        let mini_pill_item = CheckMenuItemBuilder::with_id(TRAY_VIEW_MINI_PILL, "Mini Pill")
            .checked(initial_view_mode == ViewMode::MiniPill)
            .build(app)
            .map_err(|e| format!("Failed to build Mini Pill tray item: {e}"))?;

        let unlock_click_through_item =
            MenuItemBuilder::with_id(TRAY_UNLOCK_CLICK_THROUGH, "Unlock Click-Through")
                .enabled(false)
                .build(app)
                .map_err(|e| format!("Failed to build Unlock Click-Through tray item: {e}"))?;
        let open_settings_item = MenuItemBuilder::with_id(TRAY_OPEN_SETTINGS, "Settings…")
            .build(app)
            .map_err(|e| format!("Failed to build Settings tray item: {e}"))?;
        let quit_item = MenuItemBuilder::with_id(TRAY_QUIT, "Quit TinyCaptions")
            .build(app)
            .map_err(|e| format!("Failed to build Quit tray item: {e}"))?;

        let menu = MenuBuilder::new(app)
            .item(&toggle_session_item)
            .item(&toggle_overlay_item)
            .separator()
            .item(&compact_bar_item)
            .item(&transcript_sidebar_item)
            .item(&mini_pill_item)
            .separator()
            .item(&unlock_click_through_item)
            .item(&open_settings_item)
            .separator()
            .item(&quit_item)
            .build()
            .map_err(|e| format!("Failed to build tray menu: {e}"))?;

        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .menu(&menu)
            .tooltip(initial.tooltip)
            .show_menu_on_left_click(true)
            .on_menu_event(move |app, event| {
                on_menu_action(app, event.id().as_ref());
            });

        if let Some(icon) = app.default_window_icon().cloned() {
            builder = builder.icon(icon);
        }

        let tray = builder
            .build(app)
            .map_err(|e| format!("Failed to build system tray icon: {e}"))?;

        Ok(Self {
            tray,
            toggle_session_item,
            toggle_overlay_item,
            compact_bar_item,
            transcript_sidebar_item,
            mini_pill_item,
            unlock_click_through_item,
        })
    }

    pub fn sync_state(&self, state: TrayState) {
        let snap = TrayMenuSnapshot::from_state(state);
        let _ = self.toggle_session_item.set_text(snap.session_label);
        let _ = self.toggle_overlay_item.set_text(snap.overlay_label);
        let _ = self
            .compact_bar_item
            .set_checked(snap.active_view_mode == ViewMode::CompactBar);
        let _ = self
            .transcript_sidebar_item
            .set_checked(snap.active_view_mode == ViewMode::TranscriptSidebar);
        let _ = self
            .mini_pill_item
            .set_checked(snap.active_view_mode == ViewMode::MiniPill);
        let _ = self
            .unlock_click_through_item
            .set_enabled(snap.unlock_enabled);
        let _ = self.tray.set_tooltip(Some(snap.tooltip));
        #[cfg(target_os = "macos")]
        {
            let _ = self.tray.set_title(Some(snap.title_indicator));
        }
    }
}
