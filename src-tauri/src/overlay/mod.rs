use crate::settings::{AppSettings, ViewMode, WindowBounds};
use tauri::{LogicalSize, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

pub const DEFAULT_COMPACT_BAR_WIDTH: u32 = 720;
pub const DEFAULT_COMPACT_BAR_HEIGHT: u32 = 168;
pub const MIN_COMPACT_BAR_WIDTH: u32 = 480;
pub const MIN_COMPACT_BAR_HEIGHT: u32 = 140;
pub const DEFAULT_SIDEBAR_WIDTH: u32 = 360;
pub const MIN_SIDEBAR_WIDTH: u32 = 280;
pub const MIN_SIDEBAR_HEIGHT: u32 = 300;
pub const DEFAULT_MINI_PILL_WIDTH: u32 = 184;
pub const DEFAULT_MINI_PILL_HEIGHT: u32 = 44;
pub const MIN_MINI_PILL_WIDTH: u32 = 160;
pub const MIN_MINI_PILL_HEIGHT: u32 = 40;

const EDGE_MARGIN_LOGICAL: f64 = 24.0;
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

/// Where a View Mode opens before the user has moved or resized it.
fn default_bounds(mode: ViewMode, work: WorkArea) -> WindowBounds {
    let scale = work.scale_factor;
    let edge = scaled_i32(EDGE_MARGIN_LOGICAL, scale);
    let (width, height, margin) = match mode {
        ViewMode::CompactBar => (
            scaled(DEFAULT_COMPACT_BAR_WIDTH, scale),
            scaled(DEFAULT_COMPACT_BAR_HEIGHT, scale),
            edge,
        ),
        ViewMode::TranscriptSidebar => {
            let margin = scaled_i32(SIDEBAR_MARGIN_LOGICAL, scale);
            let height = work.height.saturating_sub(2 * margin as u32);
            (scaled(DEFAULT_SIDEBAR_WIDTH, scale), height, margin)
        }
        ViewMode::MiniPill => (
            scaled(DEFAULT_MINI_PILL_WIDTH, scale),
            scaled(DEFAULT_MINI_PILL_HEIGHT, scale),
            edge,
        ),
    };
    let free_x = work.width as i32 - width as i32;
    WindowBounds {
        x: match mode {
            ViewMode::CompactBar => work.x + free_x / 2,
            ViewMode::TranscriptSidebar | ViewMode::MiniPill => work.x + free_x - margin,
        },
        y: work.y + work.height as i32 - height as i32 - margin,
        width,
        height,
    }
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
    let bounds = settings
        .view_mode_bounds
        .get(mode)
        .unwrap_or_else(|| default_bounds(mode, work));
    enforce_min_bounds(bounds, mode, work)
}

fn work_area_of(monitor: &Monitor) -> WorkArea {
    let work = monitor.work_area();
    WorkArea {
        x: work.position.x,
        y: work.position.y,
        width: work.size.width,
        height: work.size.height,
        scale_factor: monitor.scale_factor(),
    }
}

pub fn work_area_for_window(win: &WebviewWindow) -> Option<WorkArea> {
    win.current_monitor().ok()?.as_ref().map(work_area_of)
}

/// The display a saved window was last on, judged by its centre.
pub fn work_area_containing(areas: &[WorkArea], bounds: WindowBounds) -> Option<WorkArea> {
    let x = bounds.x + bounds.width as i32 / 2;
    let y = bounds.y + bounds.height as i32 / 2;
    areas.iter().copied().find(|a| {
        (a.x..a.x + a.width as i32).contains(&x) && (a.y..a.y + a.height as i32).contains(&y)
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

    // The window opens on the main display, which may not be where it was left
    let saved_display = settings
        .view_mode_bounds
        .get(settings.view_mode)
        .and_then(|saved| {
            let monitors = win.available_monitors().ok()?;
            let areas: Vec<WorkArea> = monitors.iter().map(work_area_of).collect();
            work_area_containing(&areas, saved)
        });
    if let Some(work) = saved_display.or_else(|| work_area_for_window(win)) {
        let bounds = compute_view_mode_bounds(settings.view_mode, settings, work);
        let _ = apply_window_bounds(win, bounds);
    }
}
