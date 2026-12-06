//! Оформление самой программы: цвета, фон, картинка на фоне.

use eframe::egui::{self, Color32, Stroke};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Theme {
    /// цвет кнопок, выделения
    pub accent: String,
    /// цвет фона окна
    pub bg: String,
    /// цвет текста
    pub text: String,
    /// картинка на фоне (полный путь к копии рядом с программой); пусто — нет
    pub bg_image: String,
    /// насколько затемнять картинку цветом фона, %
    pub bg_dim: f64,
}
impl Default for Theme {
    fn default() -> Self {
        PRESETS[0].1.to_theme()
    }
}

pub struct Preset {
    pub accent: &'static str,
    pub bg: &'static str,
    pub text: &'static str,
}
impl Preset {
    pub fn to_theme(&self) -> Theme {
        Theme { accent: self.accent.into(), bg: self.bg.into(), text: self.text.into(), bg_image: String::new(), bg_dim: 65.0 }
    }
}

pub const PRESETS: &[(&str, Preset)] = &[
    ("Фиолетовая", Preset { accent: "#7c70e2", bg: "#17181f", text: "#e0e2ea" }),
    ("Синяя", Preset { accent: "#4f8cff", bg: "#131923", text: "#e0e6f0" }),
    ("Мятная", Preset { accent: "#36c290", bg: "#121b19", text: "#dfeae6" }),
    ("Розовая", Preset { accent: "#e2709f", bg: "#1c1519", text: "#efe2e8" }),
    ("Оранжевая", Preset { accent: "#ec8a32", bg: "#1b1611", text: "#eee5dc" }),
    ("Красная", Preset { accent: "#de5656", bg: "#1a1313", text: "#efe0e0" }),
    ("Чёрная", Preset { accent: "#9b8cff", bg: "#000000", text: "#e6e6ea" }),
    ("Светлая", Preset { accent: "#6a5ae0", bg: "#f1f2f6", text: "#1d1f27" }),
];

pub fn hex(s: &str, fallback: Color32) -> Color32 {
    let h = s.trim().trim_start_matches('#');
    if h.len() < 6 {
        return fallback;
    }
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("zz"), 16).ok();
    match (p(0), p(2), p(4)) {
        (Some(r), Some(g), Some(b)) => Color32::from_rgb(r, g, b),
        _ => fallback,
    }
}

pub fn is_light(c: Color32) -> bool {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) > 140.0
}

/// светлее на тёмном фоне, темнее на светлом
pub fn shade(c: Color32, k: i16) -> Color32 {
    let k = if is_light(c) { -k } else { k };
    let f = |v: u8| (v as i16 + k).clamp(0, 255) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn lighten(c: Color32, k: i16) -> Color32 {
    let f = |v: u8| (v as i16 + k).clamp(0, 255) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

static ACCENT: AtomicU32 = AtomicU32::new(0x7c70e2);
static TEXT: AtomicU32 = AtomicU32::new(0xe0e2ea);
static BG: AtomicU32 = AtomicU32::new(0x17181f);

fn put(a: &AtomicU32, c: Color32) {
    a.store(((c.r() as u32) << 16) | ((c.g() as u32) << 8) | c.b() as u32, Ordering::Relaxed);
}
fn get(a: &AtomicU32) -> Color32 {
    let v = a.load(Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub fn accent() -> Color32 {
    get(&ACCENT)
}
pub fn accent_hi() -> Color32 {
    lighten(get(&ACCENT), 16)
}
pub fn text() -> Color32 {
    get(&TEXT)
}
pub fn bg() -> Color32 {
    get(&BG)
}
/// фон карточек/кнопок поверх фона окна
pub fn raised(k: i16) -> Color32 {
    shade(bg(), k)
}

/// Применить тему к egui. `has_image` — фон окна прозрачный, под ним картинка.
pub fn apply(ctx: &egui::Context, t: &Theme, has_image: bool) {
    let d = Theme::default();
    let accent = hex(&t.accent, hex(&d.accent, Color32::LIGHT_BLUE));
    let bg = hex(&t.bg, hex(&d.bg, Color32::BLACK));
    let text = hex(&t.text, hex(&d.text, Color32::WHITE));
    put(&ACCENT, accent);
    put(&TEXT, text);
    put(&BG, bg);
    let light = is_light(bg);

    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = None;
    v.panel_fill = if has_image { Color32::TRANSPARENT } else { bg };
    v.window_fill = shade(bg, 7);
    v.faint_bg_color = shade(bg, 5);
    // поля ввода чуть отличаются от фона, чтобы их было видно
    v.extreme_bg_color = shade(bg, 13);
    v.selection.bg_fill = accent;
    v.selection.stroke = Stroke::new(1.0_f32, if light { Color32::from_rgb(20, 20, 30) } else { Color32::from_rgb(236, 234, 255) });
    v.hyperlink_color = if light { accent } else { lighten(accent, 38) };
    v.window_stroke = Stroke::new(1.0_f32, shade(bg, 21));
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, shade(bg, 19));
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, text);
    for (st, k) in [(&mut w.inactive, 17), (&mut w.hovered, 27), (&mut w.active, 37), (&mut w.open, 23)] {
        let c = shade(bg, k);
        st.bg_fill = c;
        st.weak_bg_fill = c;
        st.bg_stroke = Stroke::new(1.0_f32, shade(bg, k + 9));
        st.fg_stroke = Stroke::new(1.0_f32, text);
        st.rounding = 8.0.into();
    }
    w.hovered.expansion = 1.0;
    ctx.set_visuals(v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_parse_and_shade() {
        assert_eq!(hex("#7c70e2", Color32::BLACK), Color32::from_rgb(124, 112, 226));
        assert_eq!(hex("bad", Color32::RED), Color32::RED);
        // на тёмном фоне карточки светлее, на светлом — темнее
        assert!(shade(Color32::from_rgb(20, 20, 20), 10).r() > 20);
        assert!(shade(Color32::from_rgb(240, 240, 240), 10).r() < 240);
        assert_eq!(PRESETS[0].1.to_theme(), Theme::default());
    }
}
