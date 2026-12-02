use std::{env, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr};

use windows_sys::Win32::{
    Foundation::HWND,
    System::Com::CoTaskMemFree,
    UI::{
        Controls::Dialogs::*,
        Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, ShellExecuteW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

pub fn open_https_page(owner: Option<HWND>, url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let url = crate::wide(url);
    let result = unsafe {
        ShellExecuteW(
            owner.unwrap_or(ptr::null_mut()),
            ptr::null(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

pub fn open_json_file(owner: Option<HWND>) -> Option<PathBuf> {
    file_dialog(owner, None, "JSON (*.json)\0*.json\0", "json")
}

pub fn open_executable(owner: Option<HWND>) -> Option<PathBuf> {
    file_dialog(owner, None, "Windows executable (*.exe)\0*.exe\0", "exe")
}

pub fn open_png_file(owner: Option<HWND>) -> Option<PathBuf> {
    file_dialog(owner, None, "PNG (*.png)\0*.png\0", "png")
}

pub fn save_json_file(owner: Option<HWND>, default_name: &str) -> Option<PathBuf> {
    file_dialog(owner, Some(default_name), "JSON (*.json)\0*.json\0", "json")
}

fn file_dialog(
    owner: Option<HWND>,
    default_name: Option<&str>,
    filter: &str,
    extension: &str,
) -> Option<PathBuf> {
    let mut filename = vec![0u16; 32_768];
    if let Some(name) = default_name {
        for (slot, code) in filename.iter_mut().take(32_767).zip(name.encode_utf16()) {
            *slot = code;
        }
    }
    let filter = crate::wide(filter);
    let extension = crate::wide(extension);
    let downloads = crate::wide(downloads_dir());
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner.unwrap_or(ptr::null_mut()),
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrInitialDir: downloads.as_ptr(),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        lpstrDefExt: extension.as_ptr(),
        ..Default::default()
    };
    let selected = unsafe {
        if default_name.is_some() {
            dialog.Flags |= OFN_OVERWRITEPROMPT;
            GetSaveFileNameW(&mut dialog)
        } else {
            dialog.Flags |= OFN_FILEMUSTEXIST;
            GetOpenFileNameW(&mut dialog)
        }
    };
    if selected == 0 {
        return None;
    }
    let end = filename.iter().position(|code| *code == 0)?;
    Some(PathBuf::from(OsString::from_wide(&filename[..end])))
}

pub fn downloads_dir() -> PathBuf {
    let mut path = ptr::null_mut();
    unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_Downloads, 0, ptr::null_mut(), &mut path);
        if !path.is_null() {
            let downloads = (result >= 0).then(|| {
                let length = (0..).take_while(|offset| *path.add(*offset) != 0).count();
                PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
                    path, length,
                )))
            });
            CoTaskMemFree(path.cast());
            if let Some(downloads) = downloads {
                return downloads;
            }
        }
    }
    env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(env::home_dir)
        .unwrap_or_default()
        .join("Downloads")
}
