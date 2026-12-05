use std::{
    io::{self, Cursor},
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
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

pub struct Tray {
    hwnd: HWND,
    attached: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Tray {
    pub fn start(
        english: Arc<AtomicBool>,
        send: impl Fn(Command) + Send + 'static,
    ) -> io::Result<Self> {
        let (ready_tx, ready_rx) = mpsc::sync_channel(0);
        let attached = Arc::new(AtomicBool::new(false));
        let thread_attached = Arc::clone(&attached);
        let thread = thread::Builder::new()
            .name("quota-tray".into())
            .spawn(move || {
                if let Err(error) = run_tray(&ready_tx, thread_attached, english, Box::new(send)) {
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
    english: Arc<AtomicBool>,
}

fn run_tray(
    ready: &mpsc::SyncSender<io::Result<usize>>,
    attached: Arc<AtomicBool>,
    english: Arc<AtomicBool>,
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
            english,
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
                    WM_LBUTTONUP => Some(Command::Show(View::Dashboard)),
                    WM_RBUTTONUP => popup(hwnd, state.english.load(Ordering::Relaxed)),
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

unsafe fn popup(hwnd: HWND, english: bool) -> Option<Command> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    let items = [
        (
            "打开额度总览",
            "Open dashboard",
            Command::Show(View::Dashboard),
        ),
        ("打开悬浮窗", "Open widget", Command::Show(View::Widget)),
        (
            "外观与设置",
            "Appearance & settings",
            Command::Show(View::WidgetSettings),
        ),
        ("立即换主题", "Rotate theme now", Command::RotateTheme),
        ("暂停或恢复动效", "Pause or resume effects", Command::SnoozeBurn),
        (
            "账号与数据源",
            "Accounts & connections",
            Command::Show(View::Accounts),
        ),
        (
            "悬浮窗纯显示 · 禁止按键唤醒",
            "Display only · Disable key wake",
            Command::LockClickThrough,
        ),
        (
            "解除点击穿透",
            "Disable click-through",
            Command::DisableClickThrough,
        ),
        ("关闭窗口 · 回到托盘", "Hide to tray", Command::CloseWindow),
        ("退出 QuotaMochi", "Quit QuotaMochi", Command::Quit),
    ];
    for (index, (zh, en, command)) in items.iter().enumerate() {
        if matches!(command, Command::Quit) {
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        }
        AppendMenuW(
            menu,
            MF_STRING,
            index + 1,
            wide(if english { en } else { zh }).as_ptr(),
        );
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
    items
        .into_iter()
        .nth((id as usize).wrapping_sub(1))
        .map(|(_, _, command)| command)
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
