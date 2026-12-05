use std::{ffi::c_void, io, ptr};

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

/// An owned, input-transparent surface for premultiplied BGRA pixels.
pub struct LayeredOverlay {
    hwnd: HWND,
    surface: Option<Surface>,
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
            surface: None,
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
        let [w, h] = size.map(|n| n as usize);
        if w == 0
            || h == 0
            || w.checked_mul(h) != Some(pixels.len())
            || w > i32::MAX as usize
            || h > i32::MAX as usize
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid overlay dimensions",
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
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // The DIB has width * height contiguous, top-down 32-bit pixels.
        let presented = unsafe {
            ptr::copy_nonoverlapping(pixels.as_ptr(), surface.bits, pixels.len());
            UpdateLayeredWindow(
                self.hwnd,
                ptr::null_mut(),
                &POINT {
                    x: origin[0],
                    y: origin[1],
                },
                &SIZE {
                    cx: w as i32,
                    cy: h as i32,
                },
                surface.dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            )
        };
        if presented == 0 {
            return Err(io::Error::last_os_error());
        }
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
        let mut info = BITMAPINFO {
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
                CreateDIBSection(dc, &mut info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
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
