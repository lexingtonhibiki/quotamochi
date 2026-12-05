use std::ptr;

use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        },
    },
};

pub type RectPx = RECT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

pub struct WidgetDock {
    pub edge: Edge,
    pub expanded: RectPx,
    pub tab: RectPx,
}

pub fn compute_snapped_rect(window: RectPx, work_area: RectPx, threshold_px: i32) -> (i32, i32) {
    let snap = |origin: i32, end: i32, min: i32, max: i32| {
        let [origin, end, min, max] = [origin, end, min, max].map(i64::from);
        let max = (max - (end - origin).max(0)).max(min);
        let near = (origin - min).abs();
        let far = (origin - max).abs();
        let threshold = i64::from(threshold_px.max(0));
        let position = if near <= threshold && near <= far {
            min
        } else if far <= threshold {
            max
        } else {
            origin
        };
        position.clamp(min, max) as i32
    };
    (
        snap(window.left, window.right, work_area.left, work_area.right),
        snap(window.top, window.bottom, work_area.top, work_area.bottom),
    )
}

pub fn snap_window_to_work_area(hwnd: HWND, threshold_dp: f32) -> bool {
    let Some((rect, work, scale)) = window_geometry(hwnd, None) else {
        return false;
    };
    let (x, y) = compute_snapped_rect(rect, work, (threshold_dp * scale).round() as i32);
    (x, y) != (rect.left, rect.top)
        && unsafe {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) != 0
        }
}

pub fn widget_dock(hwnd: HWND, threshold_dp: f32) -> Option<WidgetDock> {
    let monitor = crate::window::cursor_position()
        .map(|(x, y)| unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) });
    let (window, work, scale) = window_geometry(hwnd, monitor)?;
    dock_geometry(window, work, threshold_dp, scale)
}

pub fn set_widget_rect(hwnd: HWND, rect: RectPx) -> bool {
    unsafe {
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}

pub fn widget_rect(hwnd: HWND) -> Option<RectPx> {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
}

pub fn resize_widget_in_work_area(
    hwnd: HWND,
    width: u32,
    height: u32,
    keep_right: &mut bool,
) -> bool {
    let Some((current, work, scale)) = window_geometry(hwnd, None) else {
        return false;
    };
    let width = (width as f32 * scale).round() as i32;
    let height = (height as f32 * scale).round() as i32;
    let margin = (12.0 * scale).round() as i32;
    let target = resized_widget(current, work, width, height, margin, keep_right);
    set_widget_rect(hwnd, target)
}

fn resized_widget(
    current: RectPx,
    work: RectPx,
    width: i32,
    height: i32,
    margin: i32,
    keep_right: &mut bool,
) -> RectPx {
    let width = width.min(work.right - work.left);
    let height = height.min(work.bottom - work.top);
    let added = width - (current.right - current.left);
    if added > 0 {
        *keep_right = work.right - current.right < added + margin;
    }
    let x = if *keep_right {
        current.right - width
    } else {
        current.left
    };
    let x = x.clamp(work.left, work.right - width);
    let y = current.top.clamp(work.top, work.bottom - height);
    rect_at(x, y, width, height)
}

pub fn widget_expanded_rect(
    hwnd: HWND,
    dock: &WidgetDock,
    width: i32,
    height: i32,
) -> Option<RectPx> {
    let (_, work, _) = window_geometry(hwnd, None)?;
    Some(expanded_geometry(dock, work, width, height))
}

fn expanded_geometry(dock: &WidgetDock, work: RectPx, width: i32, height: i32) -> RectPx {
    let x = match dock.edge {
        Edge::Left => work.left,
        Edge::Right => work.right - width,
        _ => dock.expanded.left,
    };
    let y = match dock.edge {
        Edge::Top => work.top,
        Edge::Bottom => work.bottom - height,
        _ => dock.expanded.top,
    };
    let (x, y) = compute_snapped_rect(rect_at(x, y, width, height), work, 0);
    rect_at(x, y, width, height)
}

fn window_geometry(hwnd: HWND, monitor: Option<HMONITOR>) -> Option<(RectPx, RectPx, f32)> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT::default();
        let monitor = monitor.unwrap_or_else(|| MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
        if GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(hwnd, &mut rect) == 0 {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        Some((rect, info.rcWork, scale))
    }
}

fn dock_geometry(
    window: RectPx,
    work: RectPx,
    threshold_dp: f32,
    scale: f32,
) -> Option<WidgetDock> {
    let (edge, gap) = [
        (Edge::Left, window.left.saturating_sub(work.left)),
        (Edge::Right, work.right.saturating_sub(window.right)),
        (Edge::Top, window.top.saturating_sub(work.top)),
        (Edge::Bottom, work.bottom.saturating_sub(window.bottom)),
    ]
    .into_iter()
    .min_by_key(|&(_, gap)| gap)?;
    let threshold = (threshold_dp * scale).round() as i32;
    if gap > threshold.max(0) {
        return None;
    }

    let (x, y) = compute_snapped_rect(window, work, threshold);
    let width = window.right - window.left;
    let height = window.bottom - window.top;
    let expanded = rect_at(x, y, width, height);
    let short = (18.0 * scale).round() as i32;
    let long = (52.0 * scale).round() as i32;
    let (tab_w, tab_h) = match edge {
        Edge::Left | Edge::Right => (short, long),
        Edge::Top | Edge::Bottom => (long, short),
    };
    let tab_w = tab_w.min(work.right - work.left);
    let tab_h = tab_h.min(work.bottom - work.top);
    let tab_x = match edge {
        Edge::Left => work.left,
        Edge::Right => work.right - tab_w,
        _ => (x + (width - tab_w) / 2).clamp(work.left, work.right - tab_w),
    };
    let tab_y = match edge {
        Edge::Top => work.top,
        Edge::Bottom => work.bottom - tab_h,
        _ => (y + (height - tab_h) / 2).clamp(work.top, work.bottom - tab_h),
    };
    Some(WidgetDock {
        edge,
        expanded,
        tab: rect_at(tab_x, tab_y, tab_w, tab_h),
    })
}

fn rect_at(x: i32, y: i32, width: i32, height: i32) -> RectPx {
    RectPx {
        left: x,
        top: y,
        right: x.saturating_add(width),
        bottom: y.saturating_add(height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RectPx {
        RectPx {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_month_column_expands_and_collapses_about_the_fitting_edge() {
        let work = rect(-1920, 0, 0, 1040);
        let current = rect(-252, 80, -28, 168);
        let mut keep_right = false;
        let opened = resized_widget(current, work, 308, 88, 12, &mut keep_right);
        assert!(keep_right);
        assert_eq!((opened.left, opened.right), (-336, -28));
        let closed = resized_widget(opened, work, 224, 88, 12, &mut keep_right);
        assert_eq!((closed.left, closed.right), (current.left, current.right));

        let free = rect(-1600, 80, -1376, 168);
        let opened = resized_widget(free, work, 308, 88, 12, &mut keep_right);
        assert!(!keep_right);
        assert_eq!((opened.left, opened.right), (-1600, -1292));
    }

    #[test]
    fn snaps_each_edge_inside_the_threshold() {
        let work = rect(0, 40, 1920, 1040);
        assert_eq!(
            compute_snapped_rect(rect(12, 150, 112, 250), work, 12),
            (0, 150)
        );
        assert_eq!(
            compute_snapped_rect(rect(1810, 150, 1910, 250), work, 12),
            (1820, 150)
        );
        assert_eq!(
            compute_snapped_rect(rect(500, 48, 600, 148), work, 12),
            (500, 40)
        );
        assert_eq!(
            compute_snapped_rect(rect(500, 930, 600, 1030), work, 12),
            (500, 940)
        );
        assert_eq!(
            compute_snapped_rect(rect(13, 53, 113, 153), work, 12),
            (13, 53)
        );
    }

    #[test]
    fn handles_negative_origins_and_clamps_offscreen_positions() {
        let work = rect(-1920, -900, 0, 140);
        assert_eq!(
            compute_snapped_rect(rect(-1912, -893, -1812, -793), work, 12),
            (-1920, -900)
        );
        assert_eq!(
            compute_snapped_rect(rect(-89, 61, 11, 161), work, 12),
            (-100, 40)
        );
        assert_eq!(
            compute_snapped_rect(rect(-900, -800, 1500, 1500), work, 12),
            (-1920, -900)
        );
    }

    #[test]
    fn dock_tabs_stay_inside_each_work_edge_and_preserve_the_widget_size() {
        let work = rect(-1920, 40, 0, 1040);
        for (window, edge, tab) in [
            (
                rect(-1907, 300, -1507, 500),
                Edge::Left,
                [-1920, 361, -1893, 439],
            ),
            (rect(-410, 300, -10, 500), Edge::Right, [-27, 361, 0, 439]),
            (rect(-800, 52, -400, 252), Edge::Top, [-639, 40, -561, 67]),
            (
                rect(-800, 825, -400, 1025),
                Edge::Bottom,
                [-639, 1013, -561, 1040],
            ),
        ] {
            let dock = dock_geometry(window, work, 12.0, 1.5).unwrap();
            assert_eq!(dock.edge, edge);
            assert_eq!(
                [dock.tab.left, dock.tab.top, dock.tab.right, dock.tab.bottom],
                tab
            );
            assert_eq!(dock.expanded.right - dock.expanded.left, 400);
            assert_eq!(dock.expanded.bottom - dock.expanded.top, 200);
        }
        assert!(dock_geometry(rect(-800, 59, -400, 259), work, 12.0, 1.5).is_none());
        assert!(dock_geometry(rect(-1920, 300, -1520, 500), work, 12.0, 1.0).is_some());
        let past_right = dock_geometry(rect(-330, 300, 70, 500), work, 12.0, 1.0).unwrap();
        assert_eq!(past_right.edge, Edge::Right);
        assert_eq!(past_right.expanded.right, work.right);
        let restored = expanded_geometry(&past_right, work, 428, 195);
        assert_eq!(
            [restored.left, restored.top, restored.right, restored.bottom],
            [-428, 300, 0, 495]
        );
        let past_top = dock_geometry(rect(-428, 15, 0, 210), work, 12.0, 1.0).unwrap();
        assert_eq!(past_top.edge, Edge::Top);
    }
}
