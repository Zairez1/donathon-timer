//! Мелочи Windows: показать/спрятать окно, панель задач, автозапуск, буфер обмена.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "DonathonTimer";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn find(title: &str) -> HWND {
    let t = wide(title);
    unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) }
}

/// Текущая настройка «показывать на панели задач» (для показа окна из трея)
static SHOW_TB: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_taskbar_pref(show: bool) {
    SHOW_TB.store(show, std::sync::atomic::Ordering::Relaxed);
}

pub fn show(title: &str) {
    let h = find(title);
    if h.is_null() {
        return;
    }
    // стиль ставим, пока окно ещё скрыто — без мигания на панели задач
    set_taskbar(title, SHOW_TB.load(std::sync::atomic::Ordering::Relaxed));
    unsafe {
        ShowWindow(h, SW_SHOW);
        ShowWindow(h, SW_RESTORE);
        SetForegroundWindow(h);
    }
}

pub fn hide(title: &str) {
    let h = find(title);
    if !h.is_null() {
        unsafe {
            ShowWindow(h, SW_HIDE);
        }
    }
}

/// Показывать ли кнопку окна на панели задач (без неё окно живёт только в трее)
pub fn set_taskbar(title: &str, show: bool) {
    let h = find(title);
    if h.is_null() {
        return;
    }
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let tool = WS_EX_TOOLWINDOW as isize;
        let app = WS_EX_APPWINDOW as isize;
        let new = if show { (ex & !tool) | app } else { (ex | tool) & !app };
        if new == ex {
            return;
        }
        let visible = IsWindowVisible(h) != 0;
        if visible {
            ShowWindow(h, SW_HIDE);
        }
        SetWindowLongPtrW(h, GWL_EXSTYLE, new);
        if visible {
            ShowWindow(h, SW_SHOW);
        }
    }
}

pub fn message(text: &str) {
    let t = wide(text);
    let c = wide("Donathon Timer");
    unsafe {
        MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONINFORMATION);
    }
}

pub fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    if let Ok(mut child) = Command::new("clip").stdin(Stdio::piped()).creation_flags(NO_WINDOW).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let _ = stdin.write_all(&[0xFF, 0xFE]);
            let _ = stdin.write_all(&bytes);
        }
        let _ = child.wait();
    }
}

pub fn open_folder(path: &std::path::Path) {
    let _ = Command::new("explorer").arg(path).spawn();
}

pub fn autostart_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_NAME))
        .is_ok()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(RUN_NAME, &format!("\"{}\" --tray", exe.display())).map_err(|e| e.to_string())
    } else {
        match key.delete_value(RUN_NAME) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Окно «Открыть файл» для картинки. Блокирует — вызывать не из потока окна.
pub fn pick_image() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let filter: Vec<u16> = "Картинки (png, jpg, webp, gif, bmp)\0*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp\0Все файлы\0*.*\0\0".encode_utf16().collect();
    let title: Vec<u16> = "Картинка на фон программы\0".encode_utf16().collect();
    let mut buf = vec![0u16; 2048];
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    (len > 0).then(|| String::from_utf16_lossy(&buf[..len]).into())
}