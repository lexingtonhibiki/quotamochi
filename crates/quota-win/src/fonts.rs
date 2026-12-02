use std::{io, ptr, slice, sync::OnceLock};

use windows_sys::Win32::{
    Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, GetFileSizeEx, FILE_SHARE_READ, OPEN_EXISTING},
    System::Memory::{CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY},
};

pub struct Fonts {
    pub segoe: Option<&'static [u8]>,
    pub segoe_semibold: Option<&'static [u8]>,
    pub cjk_bold: Option<&'static [u8]>,
    pub bahnschrift: Option<&'static [u8]>,
    pub cjk: &'static [u8],
    pub cjk_index: u32,
    pub consolas: Option<&'static [u8]>,
}

pub fn load() -> io::Result<&'static Fonts> {
    static FONTS: OnceLock<io::Result<Fonts>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let (cjk, cjk_index) = map("C:/Windows/Fonts/msyh.ttc")
                .map(|bytes| (bytes, 1))
                .or_else(|_| map("C:/Windows/Fonts/simhei.ttf").map(|bytes| (bytes, 0)))?;
            Ok(Fonts {
                cjk,
                cjk_index,
                segoe: map("C:/Windows/Fonts/segoeui.ttf").ok(),
                segoe_semibold: map("C:/Windows/Fonts/seguisb.ttf").ok(),
                cjk_bold: map("C:/Windows/Fonts/msyhbd.ttc").ok(),
                bahnschrift: map("C:/Windows/Fonts/bahnschrift.ttf").ok(),
                consolas: map("C:/Windows/Fonts/CascadiaMono.ttf")
                    .or_else(|_| map("C:/Windows/Fonts/consola.ttf"))
                    .ok(),
            })
        })
        .as_ref()
        .map_err(|error| io::Error::from_raw_os_error(error.raw_os_error().unwrap_or(13)))
}

fn map(path: &str) -> io::Result<&'static [u8]> {
    unsafe {
        let file = CreateFileW(
            crate::wide(path).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let mut size = 0;
            if GetFileSizeEx(file, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            if !(1..=isize::MAX as i64).contains(&size) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mapping = CreateFileMappingW(file, ptr::null(), PAGE_READONLY, 0, 0, ptr::null());
            if mapping.is_null() {
                return Err(io::Error::last_os_error());
            }
            let address = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0).Value;
            if address.is_null() {
                let error = io::Error::last_os_error();
                CloseHandle(mapping);
                return Err(error);
            }
            // The read-only section handle and view stay live until process exit.
            Ok(slice::from_raw_parts(address.cast(), size as usize))
        })();
        CloseHandle(file);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn maps_windows_fonts_without_copying() {
        let yahei = Path::new("C:/Windows/Fonts/msyh.ttc").is_file();
        assert!(yahei || Path::new("C:/Windows/Fonts/simhei.ttf").is_file());
        let fonts = load().unwrap();
        assert!(!fonts.cjk.is_empty());
        assert_eq!(fonts.cjk_index, u32::from(yahei));
        assert!(std::ptr::eq(fonts, load().unwrap()));
        for (name, bytes) in [
            ("segoeui.ttf", fonts.segoe),
            ("consola.ttf", fonts.consolas),
        ] {
            if Path::new("C:/Windows/Fonts").join(name).is_file() {
                assert!(!bytes.unwrap().is_empty());
            }
        }
    }
}
