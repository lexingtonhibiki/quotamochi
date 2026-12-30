use std::{
    io::{self, Cursor},
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc,
    },
    thread,
};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
        },
        WindowsAndMessaging::*,
    },
};

use crate::{
    ipc::{Command, View},
    wide,
};

const CALLBACK: u32 = WM_APP + 1;
const FALLBACK_LANG_IDX: usize = 2; // English

/// Menu item labels indexed by `Language::to_u8()`:
/// `0=zh-CN, 1=zh-TW, 2=en, 3=ja, 4=ko, 5=ru, 6=de, 7=fr, 8=es, 9=pt-BR`.
const MENU_LABELS: [[&str; 10]; 10] = [
    // 0: zh-CN
    [
        "打开额度总览",
        "打开悬浮窗",
        "外观与设置",
        "立即换主题",
        "暂停或恢复动效",
        "账号与数据源",
        "悬浮窗纯显示 · 禁止按键唤醒",
        "解除点击穿透",
        "关闭窗口 · 回到托盘",
        "退出 QuotaMochi",
    ],
    // 1: zh-TW
    [
        "開啟額度總覽",
        "開啟懸浮窗",
        "外觀與設定",
        "立即切換主題",
        "暫停或恢復動效",
        "帳號與資料來源",
        "懸浮窗純顯示 · 停用按鍵喚醒",
        "解除點擊穿透",
        "關閉視窗 · 收至系統匣",
        "結束 QuotaMochi",
    ],
    // 2: en
    [
        "Open dashboard",
        "Open widget",
        "Appearance & settings",
        "Rotate theme now",
        "Pause or resume effects",
        "Accounts & connections",
        "Display only · Disable key wake",
        "Disable click-through",
        "Hide to tray",
        "Quit QuotaMochi",
    ],
    // 3: ja
    [
        "ダッシュボードを開く",
        "ウィジェットを開く",
        "外観と設定",
        "今すぐテーマを切り替え",
        "エフェクトを一時停止 / 再開",
        "アカウントと接続",
        "表示専用 · キー復帰を無効化",
        "クリックスルーを解除",
        "トレイに格納",
        "QuotaMochi を終了",
    ],
    // 4: ko
    [
        "대시보드 열기",
        "위젯 열기",
        "외관 및 설정",
        "지금 테마 전환",
        "효과 일시 중지 / 재개",
        "계정 및 연결",
        "표시 전용 · 키 깨우기 비활성화",
        "클릭 통과 해제",
        "트레이로 숨기기",
        "QuotaMochi 종료",
    ],
    // 5: ru
    [
        "Открыть обзор квот",
        "Открыть виджет",
        "Внешний вид и настройки",
        "Сменить тему сейчас",
        "Пауза / возобновить эффекты",
        "Аккаунты и источники",
        "Только показ · без пробуждения",
        "Отключить сквозные клики",
        "Свернуть в трей",
        "Выйти из QuotaMochi",
    ],
    // 6: de
    [
        "Übersicht öffnen",
        "Widget öffnen",
        "Darstellung & Einstellungen",
        "Design jetzt wechseln",
        "Effekte pausieren / fortsetzen",
        "Konten & Verbindungen",
        "Nur Anzeige · Tasten-Wecken aus",
        "Klick-Durchlass deaktivieren",
        "In den Infobereich minimieren",
        "QuotaMochi beenden",
    ],
    // 7: fr
    [
        "Ouvrir le tableau de bord",
        "Ouvrir le widget",
        "Apparence et paramètres",
        "Changer de thème maintenant",
        "Suspendre ou reprendre les effets",
        "Comptes et connexions",
        "Affichage seul · Désactiver l'éveil",
        "Désactiver le clic traversant",
        "Réduire dans la zone de notification",
        "Quitter QuotaMochi",
    ],
    // 8: es
    [
        "Abrir panel de cuotas",
        "Abrir widget",
        "Apariencia y ajustes",
        "Cambiar tema ahora",
        "Pausar o reanudar efectos",
        "Cuentas y conexiones",
        "Solo lectura · Sin activación por tecla",
        "Desactivar clic transparente",
        "Ocultar en la bandeja",
        "Salir de QuotaMochi",
    ],
    // 9: pt-BR
    [
        "Abrir painel de cotas",
        "Abrir widget",
        "Aparência e configurações",
        "Trocar tema agora",
        "Pausar ou retomar efeitos",
        "Contas e conexões",
        "Somente exibição · Sem atalho",
        "Desativar clique transparente",
        "Ocultar na bandeja",
        "Sair do QuotaMochi",
    ],
];

/// Returns the 10 localized tray menu labels for `lang_idx` (`0..=9`),
/// falling back cleanly to English (`2`) if out of range.
pub fn menu_labels(lang_idx: u8) -> &'static [&'static str; 10] {
    MENU_LABELS
        .get(usize::from(lang_idx))
        .unwrap_or(&MENU_LABELS[FALLBACK_LANG_IDX])
}

pub struct Tray {
    hwnd: HWND,
    attached: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Tray {
    /// Starts the Windows notification-area tray icon thread.
    ///
    /// `language` holds the active `Language::to_u8()` index (`0=zh-CN .. 9=pt-BR`)
    /// so language changes take effect immediately on the next right-click menu.
    pub fn start(
        language: Arc<AtomicU8>,
        send: impl Fn(Command) + Send + 'static,
    ) -> io::Result<Self> {
        let (ready_tx, ready_rx) = mpsc::sync_channel(0);
        let attached = Arc::new(AtomicBool::new(false));
        let thread_attached = Arc::clone(&attached);
        let thread = thread::Builder::new()
            .name("quota-tray".into())
            .spawn(move || {
                if let Err(error) = run_tray(&ready_tx, thread_attached, language, Box::new(send)) {
                    let _ = ready_tx.send(Err(error));
                }
            })?;
        let hwnd = ready_rx.recv().map_err(io::Error::other)?? as HWND;
        Ok(Self {
            hwnd,
            attached,
            thread: Some(thread),
        })
    }

    pub fn is_attached(&self) -> bool {
        self.attached.load(Ordering::Relaxed)
    }

    pub fn attached_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.attached)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            PostMessageW(self.hwnd, WM_CANCELMODE, 0, 0);
            PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct TrayState {
    send: Box<dyn Fn(Command) + Send>,
    taskbar_created: u32,
    data: NOTIFYICONDATAW,
    attached: Arc<AtomicBool>,
    language: Arc<AtomicU8>,
}

fn run_tray(
    ready: &mpsc::SyncSender<io::Result<usize>>,
    attached: Arc<AtomicBool>,
    language: Arc<AtomicU8>,
    send: Box<dyn Fn(Command) + Send>,
) -> io::Result<()> {
    unsafe {
        let icon = create_icon()?;
        let _icon = TrayIcon(icon);
        let class_name = wide("AIQuotaDashboardNativeTray");
        let instance = GetModuleHandleW(ptr::null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        // A hidden top-level window can own the shell menu and become foreground.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            let error = io::Error::last_os_error();
            UnregisterClassW(class_name.as_ptr(), instance);
            return Err(error);
        }
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: icon,
            ..Default::default()
        };
        let tooltip = wide("QuotaMochi");
        data.szTip[..tooltip.len()].copy_from_slice(&tooltip);
        let mut state = TrayState {
            send,
            taskbar_created,
            data,
            attached,
            language,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw mut state) as isize);
        if Shell_NotifyIconW(NIM_ADD, &state.data) != 0 {
            state.attached.store(true, Ordering::Relaxed);
        } else if !FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null()).is_null() {
            DestroyWindow(hwnd);
            UnregisterClassW(class_name.as_ptr(), instance);
            return Err(io::Error::other("Shell_NotifyIconW(NIM_ADD) failed"));
        }
        if ready.send(Ok(hwnd as usize)).is_ok() {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if state.attached.swap(false, Ordering::Relaxed) {
            Shell_NotifyIconW(NIM_DELETE, &state.data);
        }
        DestroyWindow(hwnd);
        UnregisterClassW(class_name.as_ptr(), instance);
    }
    Ok(())
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TrayState;
    if msg != 0 {
        if let Some(state) = state.as_ref() {
            if state.taskbar_created != 0 && msg == state.taskbar_created {
                if Shell_NotifyIconW(NIM_ADD, &state.data) != 0 {
                    state.attached.store(true, Ordering::Relaxed);
                }
                return 0;
            }
        }
    }
    match msg {
        WM_CLOSE => {
            PostQuitMessage(0);
            0
        }
        CALLBACK => {
            if let Some(state) = state.as_ref() {
                let command = match l as u32 {
                    WM_LBUTTONUP => Some(Command::WebDashboard),
                    WM_RBUTTONUP => popup(hwnd, state.language.load(Ordering::Relaxed)),
                    _ => None,
                };
                if let Some(command) = command {
                    (state.send)(command);
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn popup(hwnd: HWND, lang_idx: u8) -> Option<Command> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    let commands = [
        Command::WebDashboard,
        Command::Show(View::Widget),
        Command::WebPage(View::WidgetSettings),
        Command::RotateTheme,
        Command::SnoozeBurn,
        Command::WebPage(View::Accounts),
        Command::LockClickThrough,
        Command::DisableClickThrough,
        Command::CloseWindow,
        Command::Quit,
    ];
    let labels = menu_labels(lang_idx);
    for (index, (label, command)) in labels.iter().zip(&commands).enumerate() {
        if matches!(command, Command::Quit) {
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        }
        // Escape `&` so Win32 AppendMenuW renders literal ampersands instead of mnemonics.
        let escaped = label.replace('&', "&&");
        AppendMenuW(menu, MF_STRING, index + 1, wide(escaped).as_ptr());
    }
    let mut cursor = POINT::default();
    GetCursorPos(&mut cursor);
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenuEx(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
        cursor.x,
        cursor.y,
        hwnd,
        ptr::null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    commands.into_iter().nth((id as usize).wrapping_sub(1))
}

struct TrayIcon(HICON);

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

fn create_icon() -> io::Result<HICON> {
    const PNG: &[u8] = include_bytes!("../../../assets/icon.png");
    let mut decoder = png::Decoder::new(Cursor::new(PNG));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let mut pixels = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or(io::ErrorKind::InvalidData)?
    ];
    let image = reader.next_frame(&mut pixels).map_err(io::Error::other)?;
    if image.color_type != png::ColorType::Rgba {
        return Err(io::Error::other("Expected an RGBA tray icon"));
    }
    for pixel in pixels[..image.buffer_size()].chunks_exact_mut(4) {
        pixel.swap(0, 2);
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    let width = image.width as i32;
    let height = image.height as i32;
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
        let mut bits = ptr::null_mut();
        let color = CreateDIBSection(
            ptr::null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if color.is_null() {
            return Err(io::Error::last_os_error());
        }
        ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), image.buffer_size());
        let mask_bits = vec![0u8; (width as usize).div_ceil(16) * 2 * height as usize];
        let mask = CreateBitmap(width, height, 1, 1, mask_bits.as_ptr().cast());
        let result = if mask.is_null() {
            Err(io::Error::last_os_error())
        } else {
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: 1,
                hbmMask: mask,
                hbmColor: color,
                ..Default::default()
            });
            let result = if icon.is_null() {
                Err(io::Error::last_os_error())
            } else {
                Ok(icon)
            };
            DeleteObject(mask);
            result
        };
        DeleteObject(color);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ten_tray_locales_are_populated_clean_and_fall_back_to_english() {
        for idx in 0..10u8 {
            let labels = menu_labels(idx);
            assert!(
                labels.iter().all(|label| !label.trim().is_empty()),
                "empty label in lang {idx}"
            );
            assert!(labels[9].contains("QuotaMochi"), "missing app name in lang {idx}");
        }
        // Out-of-range index falls back to English (2).
        assert_eq!(menu_labels(10), menu_labels(2));
        assert_eq!(menu_labels(255), menu_labels(2));

        // Zero CJK/Han leaks in non-CJK locales, and zero Han leaks in Korean.
        for idx in [2u8, 5, 6, 7, 8, 9] {
            for label in menu_labels(idx) {
                let (han, kana, hangul) = crate::fonts::scan_scripts(label);
                assert!(
                    !han && !kana && !hangul,
                    "unexpected CJK char in lang {idx}: {label}"
                );
            }
        }
        for label in menu_labels(4) {
            let (han, kana, _) = crate::fonts::scan_scripts(label);
            assert!(!han && !kana, "unexpected Han/Kana in ko: {label}");
        }
    }
}
