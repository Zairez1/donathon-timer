//! Глобальные горячие клавиши (работают в игре и при свёрнутом окне).
//! Регистрируются через RegisterHotKey в отдельном потоке со своей очередью сообщений.

use crate::core::{log, Shared};
use eframe::egui::{self, Key};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MB_OK, MSG, WM_APP, WM_HOTKEY};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Hotkey {
    /// "toggle" — пауза/старт, "add" — добавить/убрать время
    pub action: String,
    /// для "add": минуты, может быть отрицательным
    pub minutes: f64,
    /// имя клавиши egui (A, F9, Up, PageUp…); пусто — не назначена
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}
impl Default for Hotkey {
    fn default() -> Self {
        Hotkey { action: "add".into(), minutes: 1.0, key: String::new(), ctrl: true, alt: true, shift: false }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    pub enabled: bool,
    /// короткий звук при срабатывании
    pub sound: bool,
    pub list: Vec<Hotkey>,
}
impl Default for Hotkeys {
    fn default() -> Self {
        let k = |action: &str, minutes: f64, key: &str| Hotkey { action: action.into(), minutes, key: key.into(), ..Default::default() };
        Hotkeys {
            enabled: true,
            sound: false,
            list: vec![k("toggle", 0.0, "P"), k("add", 1.0, "Up"), k("add", -1.0, "Down"), k("add", 10.0, "PageUp"), k("add", -10.0, "PageDown")],
        }
    }
}

impl Hotkey {
    /// «Ctrl+Alt+↑»
    pub fn combo_text(&self) -> String {
        if self.key.is_empty() {
            return "не назначено".into();
        }
        let mut s = String::new();
        if self.ctrl {
            s += "Ctrl+";
        }
        if self.alt {
            s += "Alt+";
        }
        if self.shift {
            s += "Shift+";
        }
        s += match self.key.as_str() {
            "Up" => "↑",
            "Down" => "↓",
            "Left" => "←",
            "Right" => "→",
            "Space" => "Пробел",
            "Minus" => "-",
            "Plus" => "+",
            "Equals" => "=",
            k => k,
        };
        s
    }

    pub fn action_text(&self) -> String {
        if self.action == "toggle" {
            "Пауза / старт".into()
        } else {
            let m = self.minutes;
            let v = if m.fract() == 0.0 { format!("{}", m.abs()) } else { format!("{:.1}", m.abs()) };
            format!("{}{} мин", if m < 0.0 { "−" } else { "+" }, v)
        }
    }
}

/// Код клавиши Windows (VK_*) для клавиши egui
pub fn vk(key: Key) -> Option<u32> {
    use Key::*;
    let letters = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    if let Some(i) = letters.iter().position(|k| *k == key) {
        return Some(0x41 + i as u32);
    }
    let digits = [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
    if let Some(i) = digits.iter().position(|k| *k == key) {
        return Some(0x30 + i as u32);
    }
    let f = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24];
    if let Some(i) = f.iter().position(|k| *k == key) {
        return Some(0x70 + i as u32);
    }
    Some(match key {
        ArrowLeft => 0x25,
        ArrowUp => 0x26,
        ArrowRight => 0x27,
        ArrowDown => 0x28,
        Space => 0x20,
        Enter => 0x0D,
        Tab => 0x09,
        Backspace => 0x08,
        Insert => 0x2D,
        Delete => 0x2E,
        Home => 0x24,
        End => 0x23,
        PageUp => 0x21,
        PageDown => 0x22,
        Minus => 0xBD,
        Plus | Equals => 0xBB,
        Comma => 0xBC,
        Period => 0xBE,
        Semicolon => 0xBA,
        Slash => 0xBF,
        Backslash => 0xDC,
        OpenBracket => 0xDB,
        CloseBracket => 0xDD,
        Backtick => 0xC0,
        Quote => 0xDE,
        _ => return None,
    })
}

/// Можно ли эту клавишу назначать без Ctrl/Alt/Shift (не мешает печатать и играть)
pub fn ok_without_mods(key: Key) -> bool {
    use Key::*;
    matches!(key, Insert | Delete | Home | End | PageUp | PageDown)
        || [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24].contains(&key)
}

/// Связь с потоком горячих клавиш
#[derive(Clone)]
pub struct Handle {
    thread: Arc<AtomicU32>,
    /// временно снять все клавиши (пока пользователь назначает новую)
    pub suspended: Arc<AtomicBool>,
    /// по каждой клавише списка: ошибка регистрации (пусто — всё хорошо)
    pub status: Arc<Mutex<Vec<String>>>,
}

impl Handle {
    /// перерегистрировать клавиши по текущим настройкам
    pub fn reload(&self) {
        let t = self.thread.load(Ordering::SeqCst);
        if t != 0 {
            unsafe { PostThreadMessageW(t, WM_APP, 0, 0) };
        }
    }
}

pub fn start(core: Shared, ctx: egui::Context) -> Handle {
    let h = Handle { thread: Arc::new(AtomicU32::new(0)), suspended: Arc::new(AtomicBool::new(false)), status: Arc::new(Mutex::new(vec![])) };
    let hh = h.clone();
    std::thread::spawn(move || unsafe {
        hh.thread.store(GetCurrentThreadId(), Ordering::SeqCst);
        let mut active: Vec<Hotkey> = vec![];
        let mut registered: Vec<i32> = vec![];
        let register = |active: &mut Vec<Hotkey>, registered: &mut Vec<i32>| {
            for id in registered.drain(..) {
                UnregisterHotKey(std::ptr::null_mut(), id);
            }
            let cfg = core.lock().unwrap().cfg.hotkeys.clone();
            *active = cfg.list.clone();
            let mut status = vec![String::new(); active.len()];
            if cfg.enabled && !hh.suspended.load(Ordering::SeqCst) {
                for (i, k) in active.iter().enumerate() {
                    let Some(code) = Key::from_name(&k.key).and_then(vk) else { continue };
                    let mut mods = MOD_NOREPEAT;
                    if k.ctrl {
                        mods |= MOD_CONTROL;
                    }
                    if k.alt {
                        mods |= MOD_ALT;
                    }
                    if k.shift {
                        mods |= MOD_SHIFT;
                    }
                    let id = i as i32 + 1;
                    if RegisterHotKey(std::ptr::null_mut(), id, mods, code) != 0 {
                        registered.push(id);
                    } else {
                        status[i] = "занята другой программой".into();
                        log(&format!("Горячая клавиша {} занята другой программой", k.combo_text()));
                    }
                }
            }
            *hh.status.lock().unwrap() = status;
            ctx.request_repaint();
        };
        register(&mut active, &mut registered);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP {
                register(&mut active, &mut registered);
            } else if msg.message == WM_HOTKEY {
                let Some(k) = active.get((msg.wParam as usize).wrapping_sub(1)) else { continue };
                let sound = {
                    let mut c = core.lock().unwrap();
                    if k.action == "toggle" {
                        if c.st.running {
                            c.pause()
                        } else {
                            c.start()
                        }
                    } else {
                        c.add_time(k.minutes * 60.0, None);
                    }
                    c.save_state();
                    c.cfg.hotkeys.sound
                };
                if sound {
                    MessageBeep(MB_OK);
                }
                ctx.request_repaint();
            }
        }
    });
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_names_map_to_vk() {
        for h in Hotkeys::default().list {
            assert!(Key::from_name(&h.key).and_then(vk).is_some(), "{}", h.key);
        }
        // имя, которое сохраняем (key.name()), читается обратно
        for k in [Key::ArrowUp, Key::PageDown, Key::Num5, Key::F9, Key::Q, Key::Minus, Key::Plus] {
            assert_eq!(Key::from_name(k.name()), Some(k));
            assert!(vk(k).is_some());
        }
        assert_eq!(vk(Key::A), Some(0x41));
        assert_eq!(vk(Key::F9), Some(0x78));
        assert_eq!(Hotkeys::default().list[1].combo_text(), "Ctrl+Alt+↑");
    }
}