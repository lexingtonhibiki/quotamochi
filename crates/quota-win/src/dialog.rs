use std::{
    env,
    ffi::OsString,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
};

use windows_sys::Win32::{
    Foundation::HWND,
    System::Com::CoTaskMemFree,
    UI::{
        Controls::Dialogs::*,
        Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, ShellExecuteW},
        WindowsAndMessaging::{
            MessageBoxW, IDOK, MB_ICONINFORMATION, MB_OKCANCEL, MB_SETFOREGROUND, SW_SHOWNORMAL,
        },
    },
};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
const FALLBACK_LANG_IDX: usize = 2; // English

/// Official Microsoft Evergreen WebView2 Runtime bootstrapper download link.
pub const WEBVIEW2_DOWNLOAD_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

const WEBVIEW2_MISSING_COPY: [(&str, &str); 10] = [
    // 0: zh-CN
    (
        "QuotaMochi — 需要 WebView2 运行时",
        "打开主仪表盘需要 Microsoft Edge WebView2 运行时（悬浮窗、系统托盘与命令行工具不受影响）。\n\n是否立即打开 Microsoft 官方下载页面？",
    ),
    // 1: zh-TW
    (
        "QuotaMochi — 需要 WebView2 執行階段",
        "開啟主儀表板需要 Microsoft Edge WebView2 執行階段（懸浮窗、系統匣與命令列工具不受影響）。\n\n是否立即開啟 Microsoft 官方下載頁面？",
    ),
    // 2: en
    (
        "QuotaMochi — WebView2 Runtime Required",
        "Opening the dashboard requires the Microsoft Edge WebView2 Runtime (the floating widget, tray menu, and CLI continue to work normally).\n\nOpen the official Microsoft download page now?",
    ),
    // 3: ja
    (
        "QuotaMochi — WebView2 ランタイムが必要です",
        "ダッシュボードを開くには Microsoft Edge WebView2 ランタイムが必要です（ウィジェット、トレイ、CLI はそのまま利用できます）。\n\nMicrosoft 公式ダウンロードページを開きますか？",
    ),
    // 4: ko
    (
        "QuotaMochi — WebView2 런타임 필요",
        "대시보드를 열려면 Microsoft Edge WebView2 런타임이 필요합니다(위젯, 트레이 메뉴 및 CLI는 정상 작동합니다).\n\n지금 Microsoft 공식 다운로드 페이지를 여시겠습니까?",
    ),
    // 5: ru
    (
        "QuotaMochi — Требуется WebView2 Runtime",
        "Для открытия панели управления требуется среда выполнения Microsoft Edge WebView2 (виджет, трей и CLI продолжают работать).\n\nОткрыть официальную страницу загрузки Microsoft?",
    ),
    // 6: de
    (
        "QuotaMochi — WebView2 Runtime erforderlich",
        "Zum Öffnen des Dashboards ist die Microsoft Edge WebView2 Runtime erforderlich (Widget, Infobereich und CLI funktionieren weiterhin).\n\nOffizielle Microsoft-Downloadseite jetzt öffnen?",
    ),
    // 7: fr
    (
        "QuotaMochi — WebView2 Runtime requis",
        "L'ouverture du tableau de bord nécessite Microsoft Edge WebView2 Runtime (le widget, la zone de notification et la CLI restent fonctionnels).\n\nOuvrir la page de téléchargement officielle de Microsoft ?",
    ),
    // 8: es
    (
        "QuotaMochi — Se requiere WebView2 Runtime",
        "Para abrir el panel de control se requiere Microsoft Edge WebView2 Runtime (el widget, la bandeja y la CLI siguen funcionando).\n\n¿Abrir ahora la página oficial de descarga de Microsoft?",
    ),
    // 9: pt-BR
    (
        "QuotaMochi — WebView2 Runtime necessário",
        "Para abrir o painel é necessário o Microsoft Edge WebView2 Runtime (o widget, a bandeja e a CLI continuam funcionando normalmente).\n\nAbrir a página oficial de download da Microsoft agora?",
    ),
];

fn is_safe_openable_directory(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    meta.is_dir() && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

pub fn open_directory(owner: Option<HWND>, path: &Path) -> bool {
    if !is_safe_openable_directory(path) {
        return false;
    }
    let verb = crate::wide("explore");
    let target = crate::wide(path);
    let result = unsafe {
        ShellExecuteW(
            owner.unwrap_or(ptr::null_mut()),
            verb.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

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

/// Returns the localized `(title, body)` copy for the WebView2 Runtime missing prompt
/// (`lang_idx: 0=zh-CN .. 9=pt-BR`, falling back to English `2`).
pub fn webview2_missing_copy(lang_idx: u8) -> (&'static str, &'static str) {
    WEBVIEW2_MISSING_COPY
        .get(usize::from(lang_idx))
        .copied()
        .unwrap_or(WEBVIEW2_MISSING_COPY[FALLBACK_LANG_IDX])
}

/// Displays a localized Win32 OK/Cancel `MessageBoxW` explaining that WebView2 Runtime
/// is required for the dashboard, and opens the official Microsoft Evergreen WebView2
/// download page if the user accepts. Returns `true` when the download page was launched.
pub fn show_webview2_missing(owner: Option<HWND>, lang_idx: u8) -> bool {
    let (title, body) = webview2_missing_copy(lang_idx);
    let title_w = crate::wide(title);
    let body_w = crate::wide(body);
    let choice = unsafe {
        MessageBoxW(
            owner.unwrap_or(ptr::null_mut()),
            body_w.as_ptr(),
            title_w.as_ptr(),
            MB_OKCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND,
        )
    };
    if choice == IDOK {
        open_https_page(owner, WEBVIEW2_DOWNLOAD_URL)
    } else {
        false
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command, time::{SystemTime, UNIX_EPOCH}};

    fn temp_test_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "qm-dialog-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn open_directory_rejects_relative_missing_file_and_reparse_point_without_shell_exec() {
        // Relative path is rejected before ShellExecuteW.
        assert!(!is_safe_openable_directory(Path::new("relative\\folder")));
        assert!(!open_directory(None, Path::new("relative\\folder")));

        let root = temp_test_dir("safe-dir");
        let missing = root.join("does-not-exist");
        assert!(!is_safe_openable_directory(&missing));
        assert!(!open_directory(None, &missing));

        let regular_file = root.join("sample.txt");
        fs::write(&regular_file, b"hello").unwrap();
        assert!(!is_safe_openable_directory(&regular_file));
        assert!(!open_directory(None, &regular_file));

        // Real absolute directory passes validation (checked via helper without launching Explorer).
        let target_dir = root.join("real-profile");
        fs::create_dir_all(&target_dir).unwrap();
        assert!(is_safe_openable_directory(&target_dir));

        // NTFS junction (reparse point) is strictly rejected before ShellExecuteW.
        let junction = root.join("junction-profile");
        let status = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                junction.to_str().unwrap(),
                target_dir.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed in temp dir");
        assert!(!is_safe_openable_directory(&junction));
        assert!(!open_directory(None, &junction));

        let _ = fs::remove_dir(&junction);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn webview2_missing_copy_covers_all_ten_locales_with_english_fallback() {
        assert!(WEBVIEW2_DOWNLOAD_URL.starts_with("https://"));
        for idx in 0..10u8 {
            let (title, body) = webview2_missing_copy(idx);
            assert!(!title.is_empty(), "empty title for lang {idx}");
            assert!(!body.is_empty(), "empty body for lang {idx}");
            assert!(title.contains("WebView2"));
            assert!(body.contains("WebView2"));
        }
        assert_eq!(webview2_missing_copy(10), webview2_missing_copy(2));
        assert_eq!(webview2_missing_copy(255), webview2_missing_copy(2));

        for idx in [2u8, 5, 6, 7, 8, 9] {
            let (title, body) = webview2_missing_copy(idx);
            for text in [title, body] {
                let (han, kana, hangul) = crate::fonts::scan_scripts(text);
                assert!(
                    !han && !kana && !hangul,
                    "unexpected CJK char in lang {idx}: {text}"
                );
            }
        }
        let (ko_title, ko_body) = webview2_missing_copy(4);
        for text in [ko_title, ko_body] {
            let (han, kana, _) = crate::fonts::scan_scripts(text);
            assert!(!han && !kana, "unexpected Han/Kana in ko: {text}");
        }
    }
}
