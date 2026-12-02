use std::{cell::Cell, ptr};

use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        },
    },
};

pub type RectPx = RECT;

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
    thread_local! { static MOVING: Cell<bool> = const { Cell::new(false) }; }

    MOVING.with(|moving| {
        if moving.get() {
            return false;
        }
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mut rect = RECT::default();
            if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) == 0
                || GetWindowRect(hwnd, &mut rect) == 0
            {
                return false;
            }
            let threshold_px = (threshold_dp * GetDpiForWindow(hwnd) as f32 / 96.0).round() as i32;
            let (x, y) = compute_snapped_rect(rect, info.rcWork, threshold_px);
            if (x, y) == (rect.left, rect.top) {
                return false;
            }
            moving.set(true);
            let moved = SetWindowPos(
                hwnd,
                ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) != 0;
            moving.set(false);
            moved
        }
    })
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
}
