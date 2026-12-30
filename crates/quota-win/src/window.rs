use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
    ptr,
    sync::atomic::{AtomicU64, Ordering},
};

use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::{
            CreateEllipticRgn, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromRect,
            MonitorFromWindow, ReleaseDC, SetDIBitsToDevice, SetWindowRgn, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        },
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_MBUTTON, VK_RBUTTON,
            VK_XBUTTON1, VK_XBUTTON2,
        },
        WindowsAndMessaging::*,
    },
};

pub use crate::overlay::{present_layered_bgra, present_layered_bgra_in_place};

const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWCP_DONOTROUND: i32 = 1;
const DWMWCP_ROUND: i32 = 2;
const DWMWA_COLOR_NONE: i32 = 0xFFFF_FFFE_u32 as i32;
const DWMWA_COLOR_DEFAULT: i32 = 0xFFFF_FFFF_u32 as i32;

pub fn application_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let png = include_bytes!("../../../assets/icon.png");
    let mut decoder = png::Decoder::new(io::Cursor::new(png.as_slice()));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if frame.color_type != png::ColorType::Rgba {
        return None;
    }
    pixels.truncate(frame.buffer_size());
    Some((pixels, frame.width, frame.height))
}

pub fn set_elliptical_window_region(hwnd: HWND, size: Option<(i32, i32)>) -> bool {
    unsafe {
        let region = match size {
            Some((width, height)) if width > 0 && height > 0 => {
                let region = CreateEllipticRgn(0, 0, width, height);
                if region.is_null() {
                    return false;
                }
                region
            }
            Some(_) => return false,
            None => ptr::null_mut(),
        };
        if SetWindowRgn(hwnd, region, 1) != 0 {
            // On success Windows owns the region.
            true
        } else {
            if !region.is_null() {
                DeleteObject(region);
            }
            false
        }
    }
}

pub fn set_always_on_top(hwnd: HWND, top: bool) {
    unsafe {
        SetWindowPos(
            hwnd,
            if top { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn reduce_motion() -> bool {
    let mut enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        )
    };
    ok != 0 && enabled == 0
}

pub fn set_skip_taskbar(hwnd: HWND, skip: bool) {
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let styles = (old & !((WS_EX_TOOLWINDOW | WS_EX_APPWINDOW) as isize))
            | if skip {
                WS_EX_TOOLWINDOW
            } else {
                WS_EX_APPWINDOW
            } as isize;
        if styles != old {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, styles);
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
    }
}

pub fn set_titlebar_theme(hwnd: HWND, dark: bool) {
    dwm_attribute(hwnd, 20, i32::from(dark));
}

pub fn set_widget_input(hwnd: HWND, click_through: bool, alpha: u8) -> bool {
    let layered = click_through || alpha < 255;
    let flags =
        if layered { WS_EX_LAYERED } else { 0 } | if click_through { WS_EX_TRANSPARENT } else { 0 };
    let mask = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new = old & !mask | flags as isize;
        if new != old {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & mask != new & mask {
                return false;
            }
        }
        if layered {
            let mut current_alpha = 0;
            let mut alpha_flags = 0;
            let alpha_matches = GetLayeredWindowAttributes(
                hwnd,
                ptr::null_mut(),
                &mut current_alpha,
                &mut alpha_flags,
            ) != 0
                && alpha_flags == LWA_ALPHA
                && current_alpha == alpha;
            if !alpha_matches && SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA) == 0 {
                if new != old {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, old);
                }
                return false;
            }
        }
        if new != old {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
        true
    }
}

pub fn widget_click_through(hwnd: HWND) -> bool {
    let mask = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    style & mask == mask
}

pub fn widget_wake_chord() -> bool {
    let down = |key| unsafe { GetAsyncKeyState(key as i32) < 0 };
    down(VK_LCONTROL)
        && down(VK_LMENU)
        && ![VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
            .into_iter()
            .any(down)
}

pub fn widget_menu(hwnd: HWND, entries: &[(&str, bool)]) -> Option<usize> {
    let (x, y) = cursor_position()?;
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for (index, (label, checked)) in entries.iter().enumerate() {
            if label.is_empty() {
                AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            } else {
                let label = crate::wide(label);
                let flags = if *checked { MF_CHECKED } else { MF_STRING };
                AppendMenuW(menu, flags, index + 1, label.as_ptr());
            }
        }
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            x,
            y,
            0,
            hwnd,
            ptr::null(),
        );
        DestroyMenu(menu);
        usize::try_from(selected).ok()?.checked_sub(1)
    }
}

/// Switches `hwnd` cleanly between `UpdateLayeredWindow` per-pixel alpha mode
/// (`per_pixel == true`) and standard `SetLayeredWindowAttributes` / GDI mode
/// (`per_pixel == false`).
///
/// Windows forbids mixing `SetLayeredWindowAttributes` and `UpdateLayeredWindow`
/// within the same `WS_EX_LAYERED` lifecycle, so this helper always strips
/// `WS_EX_LAYERED` first to reset Win32's internal layered state before
/// re-applying it for per-pixel alpha mode.
pub fn set_layered_per_pixel_mode(hwnd: HWND, per_pixel: bool) -> bool {
    let layered = WS_EX_LAYERED as isize;
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let stripped = old & !layered;
        if (old & layered) != 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, stripped);
        }
        let target = if per_pixel {
            stripped | layered
        } else {
            stripped
        };
        if per_pixel {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, target);
            if (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & layered) != layered {
                return false;
            }
        } else if (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & layered) != 0 {
            return false;
        }
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        true
    }
}

/// Updates only `WS_EX_TRANSPARENT` on a `WS_EX_LAYERED` per-pixel window without
/// calling `SetLayeredWindowAttributes` (which would break `UpdateLayeredWindow`).
pub fn set_layered_click_through(hwnd: HWND, click_through: bool) -> bool {
    let layered = WS_EX_LAYERED as isize;
    let transparent = WS_EX_TRANSPARENT as isize;
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new = if click_through {
            old | layered | transparent
        } else {
            (old | layered) & !transparent
        };
        if new != old {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            if (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & (layered | transparent))
                != (new & (layered | transparent))
            {
                return false;
            }
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
        true
    }
}

pub fn set_rounded_corners(hwnd: HWND) {
    dwm_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    dwm_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT);
}

/// Disables Windows 11 DWM rounded corners & grey window border and clears any
/// 1-bit `SetWindowRgn` clip so a per-pixel alpha Floating Orb renders cleanly.
pub fn disable_rounded_corners(hwnd: HWND) {
    dwm_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
    dwm_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    unsafe {
        SetWindowRgn(hwnd, ptr::null_mut(), 1);
    }
}

fn dwm_attribute(hwnd: HWND, attribute: u32, value: i32) {
    unsafe {
        DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4);
    }
}

pub fn get_window_origin(hwnd: HWND) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        None
    } else {
        Some((rect.left, rect.top))
    }
}

pub fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

pub fn position_widget_at(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return;
        }
        let width = (rect.right - rect.left).max(0);
        let height = (rect.bottom - rect.top).max(0);
        let target = RECT {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(height),
        };
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (final_x, final_y) = if GetMonitorInfoW(
            MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) != 0
        {
            crate::snap::compute_snapped_rect(target, monitor.rcWork, 0)
        } else {
            (x, y)
        };
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            final_x,
            final_y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn position_widget_top_right(hwnd: HWND) {
    place_in_work_area(hwnd, true);
}

pub fn position_centered(hwnd: HWND) {
    place_in_work_area(hwnd, false);
}

fn place_in_work_area(hwnd: HWND, top_right: bool) {
    unsafe {
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT::default();
        if GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        ) == 0
            || GetWindowRect(hwnd, &mut rect) == 0
        {
            return;
        }
        let work = monitor.rcWork;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let margin = (12.0 * f64::from(GetDpiForWindow(hwnd)) / 96.0).round() as i32;
        let (x, y) = if top_right {
            (
                (work.right - width - margin).max(work.left),
                work.top + margin,
            )
        } else {
            (
                work.left + ((work.right - work.left - width) / 2).max(0),
                work.top + ((work.bottom - work.top - height) / 2).max(0),
            )
        };
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_file_name(format!(".ai-quota-{}-{id}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = write(&mut file);
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn write_rgba_png(path: &Path, width: u32, height: u32, pixels: &mut [u8]) -> io::Result<()> {
    let row = width as usize * 4;
    if width == 0 || height == 0 || row.checked_mul(height as usize) != Some(pixels.len()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for pixel in pixels.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    for y in 0..height as usize / 2 {
        let opposite = (height as usize - y - 1) * row;
        let (top, bottom) = pixels.split_at_mut(opposite);
        top[y * row..(y + 1) * row].swap_with_slice(&mut bottom[..row]);
    }
    write_atomic(path, |file| {
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        writer.write_image_data(pixels).map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)
    })
}

pub fn present_bgra(hwnd: HWND, width: u32, height: u32, bgra: &[u32]) -> io::Result<()> {
    validate_bgra(width, height, bgra)?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return Err(io::Error::other("GetDC failed"));
        }
        let lines = SetDIBitsToDevice(
            dc,
            0,
            0,
            width,
            height,
            0,
            0,
            0,
            height,
            bgra.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        );
        let released = ReleaseDC(hwnd, dc);
        if lines <= 0 {
            return Err(io::Error::other("SetDIBitsToDevice failed"));
        }
        if released == 0 {
            return Err(io::Error::other("ReleaseDC failed"));
        }
    }
    Ok(())
}

pub fn write_bgra_top_down_png(
    path: &Path,
    width: u32,
    height: u32,
    bgra: &[u32],
) -> io::Result<()> {
    use std::io::Write;

    validate_bgra(width, height, bgra)?;
    write_atomic(path, |file| {
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        let mut stream = writer.stream_writer().map_err(io::Error::other)?;
        let mut rgba = Vec::with_capacity(width as usize * 4);
        for row in bgra.chunks_exact(width as usize) {
            rgba.clear();
            for pixel in row {
                let [b, g, r, _] = pixel.to_le_bytes();
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
            stream.write_all(&rgba)?;
        }
        stream.finish().map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)
    })
}

/// Writes top-down premultiplied BGRA pixels to an alpha-preserving RGBA PNG.
///
/// Unpremultiplies RGB channels (`0 < a < 255`) into straight RGBA per the PNG
/// specification so semi-transparent edges and shadows never gain dark fringes.
pub fn write_bgra_alpha_png(
    path: &Path,
    width: u32,
    height: u32,
    bgra: &[u32],
) -> io::Result<()> {
    use std::io::Write;

    validate_bgra(width, height, bgra)?;
    write_atomic(path, |file| {
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        let mut stream = writer.stream_writer().map_err(io::Error::other)?;
        let mut rgba = Vec::with_capacity(width as usize * 4);
        for row in bgra.chunks_exact(width as usize) {
            rgba.clear();
            for pixel in row {
                let [b, g, r, a] = pixel.to_le_bytes();
                let unpremul = |c: u8| {
                    if a == 0 {
                        0
                    } else if a == 255 {
                        c
                    } else {
                        ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                    }
                };
                rgba.extend_from_slice(&[unpremul(r), unpremul(g), unpremul(b), a]);
            }
            stream.write_all(&rgba)?;
        }
        stream.finish().map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)
    })
}

fn validate_bgra(width: u32, height: u32, bgra: &[u32]) -> io::Result<()> {
    if !(1..=i32::MAX as u32).contains(&width)
        || !(1..=i32::MAX as u32).contains(&height)
        || (width as usize).checked_mul(height as usize) != Some(bgra.len())
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Cursor, time::SystemTime};

    #[test]
    fn click_through_sets_alpha_and_restores_window_styles() {
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let class = crate::wide("STATIC");
        let window = TestWindow(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                80,
                80,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        });
        assert!(!window.0.is_null());
        let styles = || unsafe { GetWindowLongPtrW(window.0, GWL_EXSTYLE) };
        let original = styles();
        assert!(set_widget_input(window.0, true, 255));
        let mask = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
        assert_eq!(styles(), original | mask);
        assert!(widget_click_through(window.0));
        let mut alpha = 0;
        assert_ne!(
            unsafe {
                GetLayeredWindowAttributes(window.0, ptr::null_mut(), &mut alpha, ptr::null_mut())
            },
            0
        );
        assert_eq!(alpha, 255);
        assert!(set_widget_input(window.0, true, 38));
        assert_eq!(styles(), original | mask);
        assert!(set_widget_input(window.0, false, 180));
        assert_eq!(styles(), original | WS_EX_LAYERED as isize);
        assert!(!widget_click_through(window.0));
        assert!(set_widget_input(window.0, false, 255));
        assert!(set_widget_input(window.0, false, 255));
        assert_eq!(styles(), original);
    }

    #[test]
    fn bgra_capture_preserves_row_order_and_writes_opaque_rgba() {
        let id = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("ai-quota-bgra-{}-{id}.png", std::process::id()));
        assert_eq!(
            write_bgra_top_down_png(&path, 2, 2, &[0])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput,
        );
        write_bgra_top_down_png(&path, 1, 2, &[0x00123456, 0xffabcdef]).unwrap();
        let png = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();

        let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let mut rgba = [0; 8];
        reader.next_frame(&mut rgba).unwrap();
        assert_eq!(rgba, [0x12, 0x34, 0x56, 255, 0xab, 0xcd, 0xef, 255]);
    }

    #[test]
    fn bgra_alpha_png_preserves_alpha_and_unpremultiplies_straight_rgba() {
        let id = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ai-quota-bgra-alpha-{}-{id}.png",
            std::process::id()
        ));
        // Transparent pixel, 50%-alpha white premultiplied (128,128,128,128), opaque coral (240,96,64,255).
        let pixels = [
            u32::from_le_bytes([0, 0, 0, 0]),
            u32::from_le_bytes([128, 128, 128, 128]),
            u32::from_le_bytes([64, 96, 240, 255]),
        ];
        write_bgra_alpha_png(&path, 3, 1, &pixels).unwrap();
        let png = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();

        let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let mut rgba = [0; 12];
        reader.next_frame(&mut rgba).unwrap();
        assert_eq!(
            rgba,
            [0, 0, 0, 0, 255, 255, 255, 128, 240, 96, 64, 255]
        );
    }

    #[test]
    fn layered_per_pixel_mode_toggles_cleanly_between_lwa_and_ulw() {
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let class = crate::wide("STATIC");
        let window = TestWindow(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                72,
                72,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        });
        assert!(!window.0.is_null());

        // Start in rectangular LWA mode.
        assert!(set_widget_input(window.0, false, 200));

        // Transition to circular per-pixel alpha ULW mode.
        disable_rounded_corners(window.0);
        assert!(set_layered_per_pixel_mode(window.0, true));
        let pixels = vec![u32::from_le_bytes([32, 64, 128, 192]); 72 * 72];
        present_layered_bgra(window.0, 10, 10, 72, 72, &pixels, 230).unwrap();

        // Click-through toggle in per-pixel mode must keep ULW working.
        assert!(set_layered_click_through(window.0, true));
        assert!(widget_click_through(window.0));
        present_layered_bgra_in_place(window.0, 72, 72, &pixels, 120).unwrap();
        assert!(set_layered_click_through(window.0, false));
        assert!(!widget_click_through(window.0));

        // Transition back to rectangular LWA mode.
        assert!(set_layered_per_pixel_mode(window.0, false));
        set_rounded_corners(window.0);
        assert!(set_widget_input(window.0, false, 180));

        // Transition to per-pixel ULW mode a second time (verifying no latched LWA glitch).
        assert!(set_layered_per_pixel_mode(window.0, true));
        present_layered_bgra(window.0, 20, 20, 72, 72, &pixels, 255).unwrap();
    }
}
