use std::{cell::RefCell, ffi::c_void, io, ptr};

use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
        HGDIOBJ, SelectObject,
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow, ULW_ALPHA,
        UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        WS_POPUP,
    },
};

/// Reusable top-down 32-bit DIB section + compatible DC for zero-churn
/// premultiplied BGRA `UpdateLayeredWindow` presentation.
#[derive(Default)]
pub struct LayeredSurface {
    surface: Option<Surface>,
}

impl LayeredSurface {
    pub const fn new() -> Self {
        Self { surface: None }
    }

    /// Presents top-down premultiplied BGRA pixels to `hwnd` via `UpdateLayeredWindow`.
    ///
    /// Pass `origin = Some([x, y])` to position and present atomically, or `None` to
    /// update the surface content/size/alpha in place without moving `hwnd`.
    pub fn present(
        &mut self,
        hwnd: HWND,
        origin: Option<[i32; 2]>,
        size: [u32; 2],
        pixels: &[u32],
        constant_alpha: u8,
    ) -> io::Result<()> {
        let [w, h] = size.map(|n| n as usize);
        if w == 0
            || h == 0
            || w.checked_mul(h) != Some(pixels.len())
            || w > i32::MAX as usize
            || h > i32::MAX as usize
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid layered surface dimensions",
            ));
        }
        let surface = if let Some(surface) = self.surface.as_mut().filter(|s| s.size == size) {
            surface
        } else {
            self.surface.insert(Surface::new(size)?)
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: constant_alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let dst = origin.map(|[x, y]| POINT { x, y });
        let dst_ptr = dst.as_ref().map_or(ptr::null(), ptr::from_ref);
        let size_arg = SIZE {
            cx: w as i32,
            cy: h as i32,
        };
        let src = POINT { x: 0, y: 0 };
        // The DIB has width * height contiguous, top-down 32-bit premultiplied BGRA pixels.
        let presented = unsafe {
            ptr::copy_nonoverlapping(pixels.as_ptr(), surface.bits, pixels.len());
            UpdateLayeredWindow(
                hwnd,
                ptr::null_mut(),
                dst_ptr,
                &size_arg,
                surface.dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            )
        };
        if presented == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Drops the backing DIB section and DC immediately to release GDI resources.
    pub fn clear(&mut self) {
        self.surface = None;
    }
}

thread_local! {
    static SHARED_LAYERED_SURFACE: RefCell<LayeredSurface> = const { RefCell::new(LayeredSurface::new()) };
}

/// Presents top-down premultiplied BGRA pixels onto a `WS_EX_LAYERED` window at `(x, y)`
/// using `UpdateLayeredWindow` (`AC_SRC_OVER` + `AC_SRC_ALPHA` + `ULW_ALPHA`).
///
/// Reuses a thread-local DIB section across frames of the same size so animated
/// per-pixel alpha windows (such as the Floating Orb) avoid per-frame GDI allocation.
pub fn present_layered_bgra(
    hwnd: HWND,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    bgra: &[u32],
    constant_alpha: u8,
) -> io::Result<()> {
    SHARED_LAYERED_SURFACE.with(|cell| {
        cell.borrow_mut()
            .present(hwnd, Some([x, y]), [width, height], bgra, constant_alpha)
    })
}

/// Same as [`present_layered_bgra`], but updates pixels/size/alpha in place without
/// changing the window's screen origin.
pub fn present_layered_bgra_in_place(
    hwnd: HWND,
    width: u32,
    height: u32,
    bgra: &[u32],
    constant_alpha: u8,
) -> io::Result<()> {
    SHARED_LAYERED_SURFACE.with(|cell| {
        cell.borrow_mut()
            .present(hwnd, None, [width, height], bgra, constant_alpha)
    })
}

/// An owned, input-transparent surface for premultiplied BGRA pixels.
pub struct LayeredOverlay {
    hwnd: HWND,
    surface: LayeredSurface,
    shown: bool,
}

impl LayeredOverlay {
    pub fn new(owner: HWND) -> io::Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows_sys::w!("STATIC"),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                owner,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            hwnd,
            surface: LayeredSurface::new(),
            shown: false,
        })
    }

    pub fn present(
        &mut self,
        origin: [i32; 2],
        size: [u32; 2],
        pixels: &[u32],
        opacity: u8,
    ) -> io::Result<()> {
        self.surface
            .present(self.hwnd, Some(origin), size, pixels, opacity)?;
        if !self.shown {
            unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
            self.shown = true;
        }
        Ok(())
    }
}

impl Drop for LayeredOverlay {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

struct Surface {
    size: [u32; 2],
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
}

impl Surface {
    fn new(size: [u32; 2]) -> io::Result<Self> {
        let [width, height] = size.map(|n| n as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(ptr::null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut bits: *mut c_void = ptr::null_mut();
            let bitmap =
                CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            let previous = if bitmap.is_null() {
                ptr::null_mut()
            } else {
                SelectObject(dc, bitmap)
            };
            if previous.is_null() || previous as isize == -1 || bits.is_null() {
                let error = io::Error::last_os_error();
                if !previous.is_null() && previous as isize != -1 {
                    SelectObject(dc, previous);
                }
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return Err(error);
            }
            Ok(Self {
                size,
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
            })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
