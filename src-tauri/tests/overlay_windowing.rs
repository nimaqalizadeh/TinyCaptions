use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tinycaptions_lib::overlay::{
    compute_sidebar_bounds, compute_snap_bounds, compute_view_mode_bounds, min_size_for_view_mode,
    WorkArea, DEFAULT_COMPACT_BAR_HEIGHT, DEFAULT_COMPACT_BAR_WIDTH, DEFAULT_MINI_PILL_HEIGHT,
    DEFAULT_MINI_PILL_WIDTH, DEFAULT_SIDEBAR_WIDTH, MIN_COMPACT_BAR_HEIGHT, MIN_COMPACT_BAR_WIDTH,
};
use tinycaptions_lib::settings::{
    AppSettings, SettingsStore, SidebarDock, SnapPreset, ViewMode, ViewModeBounds, WindowBounds,
};

fn temp_settings_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir()
        .join(format!("tinycaptions-overlay-test-{name}-{nanos}"))
        .join("settings.json")
}

#[test]
fn settings_store_defaults_and_persists_overlay_view_mode_geometry_and_screen_share_protection() {
    let path = temp_settings_path("overlay-roundtrip");

    // Default settings on first launch
    let store = SettingsStore::load_or_default(path.clone());
    let defaults = store.get();
    assert_eq!(defaults.view_mode, ViewMode::CompactBar);
    assert_eq!(defaults.snap_preset, SnapPreset::Bottom);
    assert_eq!(defaults.sidebar_dock, SidebarDock::Right);
    assert!(defaults.hide_from_screen_share);
    assert_eq!(defaults.view_mode_bounds, ViewModeBounds::default());

    // Update overlay settings + per-mode window bounds and verify persistence across restart
    let updated = AppSettings {
        view_mode: ViewMode::TranscriptSidebar,
        snap_preset: SnapPreset::TopRight,
        sidebar_dock: SidebarDock::Left,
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

    // Legacy settings JSON without overlay fields still loads cleanly with defaults
    std::fs::write(
        &path,
        r#"{
            "remoteSource": "BlackHole 2ch",
            "contextWords": ["TinyCaptions"],
            "fontSize": 20,
            "backgroundOpacity": 0.9
        }"#,
    )
    .expect("writing legacy settings JSON should succeed");
    let legacy = SettingsStore::load_or_default(path.clone()).get();
    assert_eq!(legacy.view_mode, ViewMode::CompactBar);
    assert_eq!(legacy.snap_preset, SnapPreset::Bottom);
    assert_eq!(legacy.sidebar_dock, SidebarDock::Right);
    assert!(legacy.hide_from_screen_share);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn computes_all_six_snap_presets_sidebar_dock_and_clamped_restored_bounds() {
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

    let bottom = compute_snap_bounds(SnapPreset::Bottom, work, (bar_w, bar_h));
    assert_eq!(bottom.x, (2880 - 1440) / 2);
    assert_eq!(bottom.y, 50 + 1700 - bar_h as i32 - margin);
    assert_eq!((bottom.width, bottom.height), (bar_w, bar_h));

    let top = compute_snap_bounds(SnapPreset::Top, work, (bar_w, bar_h));
    assert_eq!(top.x, (2880 - 1440) / 2);
    assert_eq!(top.y, 50 + margin);

    let top_left = compute_snap_bounds(SnapPreset::TopLeft, work, (bar_w, bar_h));
    assert_eq!(top_left.x, margin);
    assert_eq!(top_left.y, 50 + margin);

    let top_right = compute_snap_bounds(SnapPreset::TopRight, work, (bar_w, bar_h));
    assert_eq!(top_right.x, 2880 - 1440 - margin);
    assert_eq!(top_right.y, 50 + margin);

    let bottom_left = compute_snap_bounds(SnapPreset::BottomLeft, work, (bar_w, bar_h));
    assert_eq!(bottom_left.x, margin);
    assert_eq!(bottom_left.y, 50 + 1700 - bar_h as i32 - margin);

    let bottom_right = compute_snap_bounds(SnapPreset::BottomRight, work, (bar_w, bar_h));
    assert_eq!(bottom_right.x, 2880 - 1440 - margin);
    assert_eq!(bottom_right.y, 50 + 1700 - bar_h as i32 - margin);

    // Transcript Sidebar docked left and right
    let sidebar_margin: i32 = 24; // 12 logical px * 2.0
    let expected_sidebar_w = DEFAULT_SIDEBAR_WIDTH * 2;
    let left_sidebar = compute_sidebar_bounds(SidebarDock::Left, work, None);
    assert_eq!(left_sidebar.x, sidebar_margin);
    assert_eq!(left_sidebar.y, 50 + sidebar_margin);
    assert_eq!(left_sidebar.width, expected_sidebar_w);
    assert_eq!(left_sidebar.height, 1700 - 2 * sidebar_margin as u32);

    let right_sidebar = compute_sidebar_bounds(SidebarDock::Right, work, None);
    assert_eq!(
        right_sidebar.x,
        2880 - expected_sidebar_w as i32 - sidebar_margin
    );
    assert_eq!(right_sidebar.y, 50 + sidebar_margin);
    assert_eq!(right_sidebar.width, expected_sidebar_w);
    assert_eq!(right_sidebar.height, 1700 - 2 * sidebar_margin as u32);

    // Mini Pill default falls back to bottom-right corner with default Mini Pill size
    let default_settings = AppSettings::default();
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
