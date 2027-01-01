use crate::settings::{AppSettings, SidebarDock, SnapPreset, ViewMode, WindowBounds};
use tauri::{LogicalSize, PhysicalPosition, PhysicalSize, WebviewWindow};

pub const DEFAULT_COMPACT_BAR_WIDTH: u32 = 720;
pub const DEFAULT_COMPACT_BAR_HEIGHT: u32 = 168;
pub const MIN_COMPACT_BAR_WIDTH: u32 = 480;
pub const MIN_COMPACT_BAR_HEIGHT: u32 = 140;
pub const DEFAULT_SIDEBAR_WIDTH: u32 = 360;
pub const MIN_SIDEBAR_WIDTH: u32 = 280;
pub const MAX_SIDEBAR_WIDTH: u32 = 600;
pub const MIN_SIDEBAR_HEIGHT: u32 = 300;
pub const DEFAULT_MINI_PILL_WIDTH: u32 = 184;
pub const DEFAULT_MINI_PILL_HEIGHT: u32 = 44;
pub const MIN_MINI_PILL_WIDTH: u32 = 160;
pub const MIN_MINI_PILL_HEIGHT: u32 = 40;

const SNAP_MARGIN_LOGICAL: f64 = 24.0;
const SIDEBAR_MARGIN_LOGICAL: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

fn scaled(logical: u32, scale_factor: f64) -> u32 {
    ((logical as f64) * scale_factor).round().max(1.0) as u32
}

fn scaled_i32(logical: f64, scale_factor: f64) -> i32 {
    (logical * scale_factor).round() as i32
}

pub fn clamp_bounds_to_work_area(bounds: WindowBounds, work: WorkArea) -> WindowBounds {
    let width = bounds.width.min(work.width).max(1);
    let height = bounds.height.min(work.height).max(1);
    let max_x = work.x + work.width as i32 - width as i32;
    let max_y = work.y + work.height as i32 - height as i32;
    WindowBounds {
        x: bounds.x.clamp(work.x, max_x.max(work.x)),
        y: bounds.y.clamp(work.y, max_y.max(work.y)),
        width,
        height,
    }
}

pub fn compute_snap_bounds(
    preset: SnapPreset,
    work: WorkArea,
    window_size: (u32, u32),
) -> WindowBounds {
    let width = window_size.0.min(work.width).max(1);
    let height = window_size.1.min(work.height).max(1);
    let margin = scaled_i32(SNAP_MARGIN_LOGICAL, work.scale_factor);

    let center_x = work.x + (work.width as i32 - width as i32) / 2;
    let left_x = work.x + margin;
    let right_x = work.x + work.width as i32 - width as i32 - margin;
    let top_y = work.y + margin;
    let bottom_y = work.y + work.height as i32 - height as i32 - margin;

    let (x, y) = match preset {
        SnapPreset::Bottom => (center_x, bottom_y),
        SnapPreset::Top => (center_x, top_y),
        SnapPreset::TopLeft => (left_x, top_y),
        SnapPreset::TopRight => (right_x, top_y),
        SnapPreset::BottomLeft => (left_x, bottom_y),
        SnapPreset::BottomRight => (right_x, bottom_y),
    };

    clamp_bounds_to_work_area(
        WindowBounds {
            x,
            y,
            width,
            height,
        },
        work,
    )
}

pub fn compute_sidebar_bounds(
    dock: SidebarDock,
    work: WorkArea,
    preferred_width: Option<u32>,
) -> WindowBounds {
    let margin = scaled_i32(SIDEBAR_MARGIN_LOGICAL, work.scale_factor);
    let min_w = scaled(MIN_SIDEBAR_WIDTH, work.scale_factor);
    let max_w = scaled(MAX_SIDEBAR_WIDTH, work.scale_factor);
    let default_w = scaled(DEFAULT_SIDEBAR_WIDTH, work.scale_factor);
    let width = preferred_width
        .unwrap_or(default_w)
        .clamp(min_w, max_w)
        .min(work.width);
    let height = work
        .height
        .saturating_sub((margin.max(0) as u32).saturating_mul(2))
        .max(1);
    let y = work.y + margin;
    let x = match dock {
        SidebarDock::Left => work.x + margin,
        SidebarDock::Right => work.x + work.width as i32 - width as i32 - margin,
    };

    clamp_bounds_to_work_area(
        WindowBounds {
            x,
            y,
            width,
            height,
        },
        work,
    )
}

pub fn min_size_for_view_mode(mode: ViewMode) -> (u32, u32) {
    match mode {
        ViewMode::CompactBar => (MIN_COMPACT_BAR_WIDTH, MIN_COMPACT_BAR_HEIGHT),
        ViewMode::TranscriptSidebar => (MIN_SIDEBAR_WIDTH, MIN_SIDEBAR_HEIGHT),
        ViewMode::MiniPill => (MIN_MINI_PILL_WIDTH, MIN_MINI_PILL_HEIGHT),
    }
}

pub fn apply_min_size_for_view_mode(win: &WebviewWindow, mode: ViewMode) {
    let (min_w, min_h) = min_size_for_view_mode(mode);
    let _ = win.set_min_size(Some(LogicalSize::new(min_w as f64, min_h as f64)));
}

fn enforce_min_bounds(mut bounds: WindowBounds, mode: ViewMode, work: WorkArea) -> WindowBounds {
    let (min_w_logical, min_h_logical) = min_size_for_view_mode(mode);
    bounds.width = bounds.width.max(scaled(min_w_logical, work.scale_factor));
    bounds.height = bounds.height.max(scaled(min_h_logical, work.scale_factor));
    clamp_bounds_to_work_area(bounds, work)
}

pub fn compute_view_mode_bounds(
    mode: ViewMode,
    settings: &AppSettings,
    work: WorkArea,
) -> WindowBounds {
    match mode {
        ViewMode::CompactBar => {
            if let Some(saved) = settings.view_mode_bounds.compact_bar {
                enforce_min_bounds(saved, mode, work)
            } else {
                let w = scaled(DEFAULT_COMPACT_BAR_WIDTH, work.scale_factor);
                let h = scaled(DEFAULT_COMPACT_BAR_HEIGHT, work.scale_factor);
                compute_snap_bounds(settings.snap_preset, work, (w, h))
            }
        }
        ViewMode::TranscriptSidebar => compute_sidebar_bounds(
            settings.sidebar_dock,
            work,
            settings
                .view_mode_bounds
                .transcript_sidebar
                .map(|b| b.width),
        ),
        ViewMode::MiniPill => {
            if let Some(saved) = settings.view_mode_bounds.mini_pill {
                enforce_min_bounds(saved, mode, work)
            } else {
                let w = scaled(DEFAULT_MINI_PILL_WIDTH, work.scale_factor);
                let h = scaled(DEFAULT_MINI_PILL_HEIGHT, work.scale_factor);
                compute_snap_bounds(SnapPreset::BottomRight, work, (w, h))
            }
        }
    }
}

pub fn work_area_for_window(win: &WebviewWindow) -> Option<WorkArea> {
    let monitor = win.current_monitor().ok()??;
    let work = monitor.work_area();
    Some(WorkArea {
        x: work.position.x,
        y: work.position.y,
        width: work.size.width,
        height: work.size.height,
        scale_factor: monitor.scale_factor(),
    })
}

pub fn apply_window_bounds(win: &WebviewWindow, bounds: WindowBounds) -> Result<(), String> {
    win.set_size(PhysicalSize::new(bounds.width, bounds.height))
        .map_err(|e| format!("Failed to resize Caption Overlay: {e}"))?;
    win.set_position(PhysicalPosition::new(bounds.x, bounds.y))
        .map_err(|e| format!("Failed to position Caption Overlay: {e}"))?;
    Ok(())
}

pub fn configure_overlay_window(win: &WebviewWindow, settings: &AppSettings) {
    let _ = win.set_always_on_top(true);
    let _ = win.set_visible_on_all_workspaces(true);
    let _ = win.set_content_protected(settings.hide_from_screen_share);
    apply_min_size_for_view_mode(win, settings.view_mode);

    if let Some(work) = work_area_for_window(win) {
        let bounds = compute_view_mode_bounds(settings.view_mode, settings, work);
        let _ = apply_window_bounds(win, bounds);
    }
}
