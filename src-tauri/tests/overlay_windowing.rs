mod common;

use common::temp_path;
use tinycaptions_lib::overlay::{
    compute_view_mode_bounds, min_size_for_view_mode, work_area_containing, WorkArea,
    DEFAULT_COMPACT_BAR_HEIGHT, DEFAULT_COMPACT_BAR_WIDTH, DEFAULT_MINI_PILL_HEIGHT,
    DEFAULT_MINI_PILL_WIDTH, DEFAULT_SIDEBAR_WIDTH, MIN_COMPACT_BAR_HEIGHT, MIN_COMPACT_BAR_WIDTH,
};
use tinycaptions_lib::settings::{
    AppSettings, SettingsStore, ViewMode, ViewModeBounds, WindowBounds,
};

#[test]
fn settings_store_defaults_and_persists_overlay_view_mode_geometry_and_screen_share_protection() {
    let path = temp_path("overlay-roundtrip").join("settings.json");

    // Default settings on first launch
    let store = SettingsStore::load_or_default(path.clone());
    let defaults = store.get();
    assert_eq!(defaults.view_mode, ViewMode::CompactBar);
    assert!(defaults.hide_from_screen_share);
    assert_eq!(defaults.view_mode_bounds, ViewModeBounds::default());

    // Update overlay settings + per-mode window bounds and verify persistence across restart
    let updated = AppSettings {
        view_mode: ViewMode::TranscriptSidebar,
        hide_from_screen_share: false,
        view_mode_bounds: ViewModeBounds {
            compact_bar: Some(WindowBounds {
                x: 200,
                y: 800,
                width: 1440,
                height: 240,
            }),
            transcript_sidebar: Some(WindowBounds {
                x: 24,
                y: 74,
                width: 760,
                height: 1600,
            }),
            mini_pill: Some(WindowBounds {
                x: 2400,
                y: 120,
                width: 368,
                height: 88,
            }),
        },
        ..defaults
    };

    let saved = store
        .update(updated.clone())
        .expect("updating overlay settings should succeed");
    assert_eq!(saved, updated);

    // Reload from disk to simulate app restart
    let reloaded = SettingsStore::load_or_default(path.clone()).get();
    assert_eq!(reloaded, saved);

    // Older settings JSON still loads: missing fields get defaults, removed ones are ignored
    std::fs::write(
        &path,
        r#"{
            "remoteSource": "BlackHole 2ch",
            "contextWords": ["TinyCaptions"],
            "fontSize": 20,
            "backgroundOpacity": 0.9,
            "snapPreset": "topRight",
            "sidebarDock": "left"
        }"#,
    )
    .expect("writing legacy settings JSON should succeed");
    let legacy = SettingsStore::load_or_default(path.clone()).get();
    assert_eq!(legacy.view_mode, ViewMode::CompactBar);
    assert!(legacy.hide_from_screen_share);
    assert_eq!(legacy.font_size, 20);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn computes_default_bounds_and_clamps_restored_bounds() {
    // 2x Retina display with macOS menu bar (y=50) and Dock at bottom
    let work = WorkArea {
        x: 0,
        y: 50,
        width: 2880,
        height: 1700,
        scale_factor: 2.0,
    };
    let bar_w = DEFAULT_COMPACT_BAR_WIDTH * 2;
    let bar_h = DEFAULT_COMPACT_BAR_HEIGHT * 2;
    let margin = 48; // 24 logical px * 2.0

    let default_settings = AppSettings::default();
    let bottom = compute_view_mode_bounds(ViewMode::CompactBar, &default_settings, work);
    assert_eq!(bottom.x, (2880 - 1440) / 2);
    assert_eq!(bottom.y, 50 + 1700 - bar_h as i32 - margin);
    assert_eq!((bottom.width, bottom.height), (bar_w, bar_h));

    let sidebar_margin: i32 = 24; // 12 logical px * 2.0
    let sidebar = compute_view_mode_bounds(ViewMode::TranscriptSidebar, &default_settings, work);
    assert_eq!(sidebar.width, DEFAULT_SIDEBAR_WIDTH * 2);
    assert_eq!(sidebar.x, 2880 - sidebar.width as i32 - sidebar_margin);
    assert_eq!(sidebar.y, 50 + sidebar_margin);
    assert_eq!(sidebar.height, 1700 - 2 * sidebar_margin as u32);

    // A sidebar the user moved reopens where they left it
    let moved = WindowBounds {
        x: 30,
        y: 200,
        width: 800,
        height: 1000,
    };
    let mut moved_settings = AppSettings::default();
    moved_settings.view_mode_bounds.transcript_sidebar = Some(moved);
    assert_eq!(
        compute_view_mode_bounds(ViewMode::TranscriptSidebar, &moved_settings, work),
        moved
    );

    // Bounds left on a second display are matched to that display
    let second = WorkArea { x: 2880, ..work };
    let on_second = WindowBounds { x: 3000, ..moved };
    assert_eq!(work_area_containing(&[work, second], on_second), Some(second));
    assert_eq!(work_area_containing(&[work], on_second), None);

    // Mini Pill default falls back to bottom-right corner with default Mini Pill size
    let mini_default = compute_view_mode_bounds(ViewMode::MiniPill, &default_settings, work);
    assert_eq!(mini_default.width, DEFAULT_MINI_PILL_WIDTH * 2);
    assert_eq!(mini_default.height, DEFAULT_MINI_PILL_HEIGHT * 2);
    assert_eq!(mini_default.x, 2880 - mini_default.width as i32 - margin);
    assert_eq!(
        mini_default.y,
        50 + 1700 - mini_default.height as i32 - margin
    );

    // Restoring off-screen saved bounds clamps cleanly into the current work area
    let mut offscreen_settings = AppSettings::default();
    offscreen_settings.view_mode_bounds.compact_bar = Some(WindowBounds {
        x: 9999,
        y: -500,
        width: bar_w,
        height: bar_h,
    });
    let clamped = compute_view_mode_bounds(ViewMode::CompactBar, &offscreen_settings, work);
    assert_eq!(clamped.x, 2880 - bar_w as i32);
    assert_eq!(clamped.y, 50);

    // Tiny saved Compact Bar bounds are clamped up to the minimum usable size
    let mut tiny_settings = AppSettings::default();
    tiny_settings.view_mode_bounds.compact_bar = Some(WindowBounds {
        x: 100,
        y: 100,
        width: 40,
        height: 10,
    });
    let enforced = compute_view_mode_bounds(ViewMode::CompactBar, &tiny_settings, work);
    assert_eq!(enforced.width, MIN_COMPACT_BAR_WIDTH * 2);
    assert_eq!(enforced.height, MIN_COMPACT_BAR_HEIGHT * 2);
    assert_eq!(
        min_size_for_view_mode(ViewMode::CompactBar),
        (MIN_COMPACT_BAR_WIDTH, MIN_COMPACT_BAR_HEIGHT)
    );
}
