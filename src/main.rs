//! Donathon Timer — таймер донатона для OBS (DonatePay + Donatello).
//! Нативное окно настроек (egui) + значок в трее + маленький локальный сервер,
//! с которого OBS берёт сам таймер через источник «Браузер».

#![windows_subsystem = "windows"]

mod core;
mod hotkeys;
mod net;
mod presets;
mod rates;
mod services;
mod stats;
mod theme;
mod twitch;
mod update;
mod win;

use crate::core::{base_dir, now, Core, Overlay, Shared};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, RichText, Stroke, Vec2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TITLE: &str = "Donathon Timer";
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

// спокойная палитра: приглушённые цвета, текст не чисто белый — глаза не устают
const MUTED: Color32 = Color32::from_rgb(136, 140, 156);
const OK: Color32 = Color32::from_rgb(98, 196, 148);
const ERR: Color32 = Color32::from_rgb(226, 112, 112);
const WARN: Color32 = Color32::from_rgb(222, 184, 116);

/// плавное замедление в конце (0..1 → 0..1)
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

const FONTS: &[&str] = &[
    "Rubik", "Montserrat", "Unbounded", "Exo 2", "Tektur", "Oswald", "Russo One", "Dela Gothic One",
    "Rubik Mono One", "Press Start 2P", "JetBrains Mono", "Roboto Mono", "Comfortaa", "Play", "Lobster",
    "Orbitron", "Bebas Neue", "Bungee",
];
const CURRENCIES: &[(&str, &str)] = &[("RUB", "₽"), ("UAH", "₴"), ("USD", "$"), ("EUR", "€")];

fn port() -> u16 {
    std::env::var("DONATHON_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(17890)
}

fn overlay_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/overlay")
}

fn sym(cur: &str) -> &str {
    CURRENCIES.iter().find(|(c, _)| *c == cur).map(|(_, s)| *s).unwrap_or(cur)
}

fn fmt_hms(secs: f64) -> String {
    let s = secs.max(0.0).ceil() as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

fn fmt_add(secs: i64) -> String {
    let sign = if secs < 0 { "−" } else { "+" };
    let s = secs.unsigned_abs();
    if s >= 3600 {
        format!("{sign}{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{sign}{}:{:02}", s / 60, s % 60)
    }
}

fn ago(ts: f64) -> String {
    let s = (now() - ts).max(0.0) as u64;
    match s {
        0..=59 => format!("{s} сек назад"),
        60..=3599 => format!("{} мин назад", s / 60),
        3600..=86399 => format!("{} ч назад", s / 3600),
        _ => format!("{} дн. назад", s / 86400),
    }
}

fn hex_rgb(s: &str) -> [u8; 3] {
    let h = s.trim_start_matches('#');
    let p = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).unwrap_or(255);
    if h.len() >= 6 {
        [p(0), p(2), p(4)]
    } else {
        [255, 255, 255]
    }
}

fn color(s: &str) -> Color32 {
    let [r, g, b] = hex_rgb(s);
    Color32::from_rgb(r, g, b)
}

fn color_edit(ui: &mut egui::Ui, hex: &mut String) {
    let mut c = hex_rgb(hex);
    if egui::color_picker::color_edit_button_srgb(ui, &mut c).changed() {
        *hex = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    }
}

fn load_icon() -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(ICON_PNG).expect("icon").to_rgba8();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

fn show_main(ctx: &egui::Context) {
    win::show(TITLE);
    ctx.request_repaint();
}


// ------------------------------------------------------------------ приложение

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Timer,
    Services,
    Twitch,
    Rules,
    Look,
    Donations,
    Stats,
    Program,
}

struct App {
    core: Shared,
    port: u16,
    tab: Tab,
    tokens: [String; services::COUNT],
    da_setup: bool,
    tw_setup: bool,
    /// анимации: прибавка времени и смена вкладки
    last_total: Option<f64>,
    bump: Option<(Instant, f64)>,
    shown_tab: Tab,
    tab_since: Instant,
    presets: presets::Store,
    style_name: String,
    set_h: u32,
    set_m: u32,
    confirm_reset: bool,
    confirm_quit: bool,
    confirm_stats: bool,
    test_name: String,
    test_amount: f64,
    test_cur: String,
    dirty_since: Option<Instant>,
    toast: Option<(String, Instant)>,
    app_error: String,
    hide_frames: u8,
    upd: update::UpdState,
    next_check: Instant,
    _tray: Option<TrayIcon>,
    hk: hotkeys::Handle,
    /// какую горячую клавишу сейчас назначаем
    capturing: Option<usize>,
    capture_msg: String,
    /// картинка на фоне программы: путь и загруженная текстура
    bg_path: String,
    bg_tex: Option<egui::TextureHandle>,
    bg_err: String,
    applied_theme: Option<(theme::Theme, bool)>,
    /// выбранный в окне выбора файл (окно открывается в отдельном потоке)
    picked: Arc<Mutex<Option<std::path::PathBuf>>>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, core: Shared, port: u16, start_hidden: bool) -> Self {
        setup_style(&cc.egui_ctx);
        let tray = make_tray(cc.egui_ctx.clone(), core.clone(), port);
        let hk = hotkeys::start(core.clone(), cc.egui_ctx.clone());
        rates::watch(core.clone(), cc.egui_ctx.clone());
        let ctx = cc.egui_ctx.clone();
        net::set_show_hook(Box::new(move || show_main(&ctx)));
        App {
            core,
            port,
            tab: Tab::Timer,
            tokens: Default::default(),
            da_setup: false,
            tw_setup: false,
            last_total: None,
            bump: None,
            shown_tab: Tab::Timer,
            tab_since: Instant::now(),
            presets: presets::load(),
            style_name: String::new(),
            set_h: 1,
            set_m: 0,
            confirm_reset: false,
            confirm_quit: false,
            confirm_stats: false,
            test_name: "Тестовый зритель".into(),
            test_amount: 100.0,
            test_cur: "RUB".into(),
            dirty_since: None,
            toast: None,
            app_error: String::new(),
            hide_frames: if start_hidden { 3 } else { 0 },
            upd: update::new_state(),
            next_check: Instant::now() + Duration::from_secs(5),
            _tray: tray,
            hk,
            capturing: None,
            capture_msg: String::new(),
            bg_path: String::new(),
            bg_tex: None,
            bg_err: String::new(),
            applied_theme: None,
            picked: Default::default(),
        }
    }

    fn toast(&mut self, s: &str) {
        self.toast = Some((s.to_string(), Instant::now()));
    }
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::Path::new(r"C:\Windows\Fonts");
    if let Ok(b) = std::fs::read(dir.join("segoeui.ttf")) {
        fonts.font_data.insert("segoe".into(), egui::FontData::from_owned(b));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "segoe".into());
    }
    if let Ok(b) = std::fs::read(dir.join("segoeuib.ttf")) {
        fonts.font_data.insert("segoeb".into(), egui::FontData::from_owned(b));
        let mut fam = vec!["segoeb".to_string()];
        fam.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
        fonts.families.insert(FontFamily::Name("bold".into()), fam);
    } else {
        let fam = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name("bold".into()), fam);
    }
    ctx.set_fonts(fonts);

    // цвета — по теме из настроек (theme::apply в update)
    theme::apply(ctx, &theme::Theme::default(), false);
    ctx.style_mut(|s| {
        // все переходы цвета (наведение, нажатие) — плавные
        s.animation_time = 0.18;
        s.spacing.item_spacing = Vec2::new(8.0, 7.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(15.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(15.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.5));
    });
}

fn make_tray(ctx: egui::Context, core: Shared, port: u16) -> Option<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new("Открыть настройки", true, None);
    let copy = MenuItem::new("Скопировать ссылку для OBS", true, None);
    let folder = MenuItem::new("Открыть папку программы", true, None);
    let quit = MenuItem::new("Выключить таймер", true, None);
    menu.append(&open).ok()?;
    menu.append(&copy).ok()?;
    menu.append(&folder).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;
    let (oid, cid, fid, qid) = (open.id().clone(), copy.id().clone(), folder.id().clone(), quit.id().clone());

    let ctx1 = ctx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == oid {
            show_main(&ctx1);
        } else if e.id == cid {
            win::copy_to_clipboard(&overlay_url(port));
        } else if e.id == fid {
            win::open_folder(&base_dir());
        } else if e.id == qid {
            core.lock().unwrap().save_state();
            std::process::exit(0);
        }
    }));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show_main(&ctx);
        }
    }));

    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let small = image::imageops::resize(&img, 32, 32, image::imageops::FilterType::Lanczos3);
    let icon = tray_icon::Icon::from_rgba(small.into_raw(), 32, 32).ok()?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Donathon Timer — работает")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
        .ok()
}

/// Официальный значок сервиса (текстура грузится один раз)
fn service_icon(ctx: &egui::Context, info: &services::SvcInfo) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("svc_icon", info.key));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        return t;
    }
    let tex = image::load_from_memory(info.icon).ok().map(|img| {
        // обрезать прозрачные поля, чтобы все значки были одного размера
        let rgba = img.to_rgba8();
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (x, y, p) in rgba.enumerate_pixels() {
            if p[3] > 16 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
        let img = if x1 > x0 && y1 > y0 {
            let side = (x1 - x0 + 1).max(y1 - y0 + 1);
            let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
            let (sx, sy) = (cx.saturating_sub(side / 2).min(img.width() - side.min(img.width())), cy.saturating_sub(side / 2).min(img.height() - side.min(img.height())));
            img.crop_imm(sx, sy, side.min(img.width()), side.min(img.height()))
        } else {
            img
        };
        let img = img.resize(96, 96, image::imageops::FilterType::Lanczos3).to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        ctx.load_texture(format!("svc_{}", info.key), ci, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// Значок сервиса: его настоящая иконка, а если не прочиталась — цветная плашка с буквами
fn badge(ui: &mut egui::Ui, info: &services::SvcInfo, size: f32) {
    if let Some(tex) = service_icon(ui.ctx(), info) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        egui::Image::new(&tex).rounding(size * 0.24).paint_at(ui, rect);
        return;
    }
    let w = if info.badge.len() > 2 { size * 1.35 } else { size };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, size), egui::Sense::hover());
    let [r, g, b] = info.color;
    let p = ui.painter();
    p.rect_filled(rect, size * 0.26, Color32::from_rgb(r, g, b));
    if info.color.iter().all(|&c| c < 40) {
        p.rect_stroke(rect, size * 0.26, Stroke::new(1.0_f32, Color32::from_gray(90)));
    }
    let [tr, tg, tb] = info.badge_text;
    let fs = if info.badge.len() > 2 { size * 0.36 } else if info.badge.len() == 2 { size * 0.42 } else { size * 0.55 };
    p.text(rect.center(), Align2::CENTER_CENTER, info.badge, FontId::new(fs, FontFamily::Name("bold".into())), Color32::from_rgb(tr, tg, tb));
}

/// 1234567.5 -> "1 234 567,5"
fn fmt_money(v: f64) -> String {
    let neg = v < 0.0;
    let cents = (v.abs() * 100.0).round() as u64;
    let (int, frac) = (cents / 100, cents % 100);
    let digits = int.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(ch);
    }
    if frac > 0 {
        let f = format!("{frac:02}");
        out.push(',');
        out.push_str(f.trim_end_matches('0'));
    }
    if neg { format!("-{out}") } else { out }
}

/// Текстовый отчёт для чата/соцсетей
fn stats_text(rep: &stats::Report, s: &stats::Stats, cfg: &stats::StatsCfg) -> String {
    let bs = sym(&cfg.base);
    let mut t = String::from("📊 Итоги донатона\n\n");
    t += &format!("Собрано: {} {bs} (на руки ≈ {} {bs})\n", fmt_money(rep.gross), fmt_money(rep.net));
    t += &format!("Донатов: {}\n", rep.count);
    if !rep.rows.is_empty() {
        t += "\nПо сервисам:\n";
        for r in &rep.rows {
            t += &format!(
                "• {}: {} шт., {} {} (комиссия {}% → {} {}), самый крупный {} {}\n",
                r.source,
                r.money.count,
                fmt_money(r.money.sum),
                sym(&r.currency),
                r.fee,
                fmt_money(r.net),
                sym(&r.currency),
                fmt_money(r.money.max),
                sym(&r.currency)
            );
        }
    }
    let g = |k: &str| s.twitch.get(k).copied().unwrap_or(0);
    if !s.twitch.is_empty() {
        t += &format!(
            "\nTwitch: подписок {} (Prime {}, подарков {}), фолловеров {}, рейдов {}, битов {}\n",
            rep.subs,
            g("prime"),
            g("gift"),
            g("follow"),
            g("raid"),
            g("bits")
        );
    }
    if !rep.top.is_empty() {
        t += "\nТоп донатеров:\n";
        for (i, (n, v)) in rep.top.iter().take(5).enumerate() {
            t += &format!("{}. {n} — {} {bs}\n", i + 1, fmt_money(*v));
        }
    }
    let total: f64 = s.seconds.values().sum();
    if total > 0.0 {
        t += &format!("\nДобавлено времени: {}\n", fmt_hms(total));
    }
    t
}

/// Карточка правила Twitch: галочка, секунды, «проверить». Возвращает true, если нажали «проверить».
fn tw_row(ui: &mut egui::Ui, r: &mut core::TwRule, title: &str, unit: &str, sub: &str, extra: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut test = false;
    egui::Frame::group(ui.style()).rounding(8.0).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 26.0;
            ui.checkbox(&mut r.on, RichText::new(title).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                test = ui.button("проверить").clicked();
                ui.add_sized([90.0, 26.0], egui::DragValue::new(&mut r.seconds).range(0.0..=86_400.0).speed(1.0).suffix(unit));
            });
        });
        if !sub.is_empty() {
            hint(ui, sub);
        }
        extra(ui);
    });
    ui.add_space(4.0);
    test
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).size(13.0).color(MUTED).strong());
    ui.add_space(2.0);
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(MUTED));
}

/// Большая кнопка: цвет плавно светлеет при наведении
fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32, hover: Color32) -> egui::Response {
    let id = ui.id().with(("big_btn", text));
    let hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let t = ui.ctx().animate_bool_with_time(id, hovered, 0.18);
    let b = egui::Button::new(RichText::new(text).size(17.0).strong().color(if theme::is_light(fill) { Color32::from_rgb(24, 24, 32) } else { Color32::from_rgb(244, 244, 250) }))
        .fill(lerp_color(fill, hover, t))
        .stroke(Stroke::NONE)
        .rounding(10.0);
    let r = ui.add_sized([ui.available_width(), 40.0], b);
    ui.ctx().data_mut(|d| d.insert_temp(id, r.hovered()));
    r
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(250));

        // крестик = спрятать в трей, таймер продолжает работать
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            win::hide(TITLE);
        }

        let core = self.core.clone();
        let mut c = core.lock().unwrap();
        // eframe сам показывает окно после первого кадра — при запуске в трей прячем обратно
        if self.hide_frames > 0 {
            self.hide_frames -= 1;
            win::hide(TITLE);
            ctx.request_repaint();
        }
        // winit перезаписывает стиль окна при показе — держим «панель задач» как в настройках
        win::set_taskbar_pref(c.cfg.app.show_in_taskbar);
        win::set_taskbar(TITLE, c.cfg.app.show_in_taskbar);
        // без панели задач «свернуть» тоже прячет в трей
        if !c.cfg.app.show_in_taskbar && ctx.input(|i| i.viewport().minimized == Some(true)) {
            win::hide(TITLE);
        }
        // выбранная картинка для фона — копируем к программе
        if let Some(src) = self.picked.lock().unwrap().take() {
            match set_bg_image(ctx, &src) {
                Ok(path) => {
                    c.cfg.theme.bg_image = path;
                    self.bg_err.clear();
                }
                Err(e) => self.bg_err = e,
            }
        }
        let before = c.cfg.clone();
        self.sync_theme(ctx, &c.cfg.theme);
        if let Some(tex) = &self.bg_tex {
            paint_bg(ctx, tex, c.cfg.theme.bg_dim);
        }
        // проверка обновлений: через 5 с после запуска и потом раз в 6 часов
        if c.cfg.app.auto_update && Instant::now() >= self.next_check {
            self.next_check = Instant::now() + Duration::from_secs(6 * 3600);
            update::check(&self.upd, true, ctx.clone());
            presets::fetch(&self.presets, ctx.clone());
        }
        let upd = self.upd.lock().unwrap().clone();

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            match &upd {
                update::Status::Available { version, .. } => {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Вышла новая версия {version}")).color(OK).strong());
                        if ui.button("Обновить сейчас").clicked() {
                            update::install(&self.upd, self.core.clone(), ctx.clone());
                        }
                        if ui.small_button("подробнее").clicked() {
                            self.tab = Tab::Program;
                        }
                    });
                }
                update::Status::Downloading { done, total, .. } => {
                    ui.add_space(6.0);
                    let frac = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(frac).text(format!("Скачиваю обновление… {:.1} МБ", *done as f64 / 1048576.0)));
                }
                _ => {}
            }
            ui.add_space(8.0);
            let rem = c.remaining();
            // прибавилось время (донат, Twitch, кнопки) — мягкая вспышка и всплывающее «+5:00»
            let total = c.st.total_added;
            if let Some(prev) = self.last_total {
                if total > prev + 0.5 {
                    self.bump = Some((Instant::now(), total - prev));
                } else if total < prev {
                    self.bump = None; // сброс
                }
            }
            self.last_total = Some(total);
            let bump_t = self.bump.map(|(at, _)| at.elapsed().as_secs_f32());
            if matches!(bump_t, Some(t) if t > 1.8) {
                self.bump = None;
            }
            ui.vertical_centered(|ui| {
                let paused = if theme::is_light(theme::bg()) { Color32::from_rgb(176, 120, 28) } else { WARN };
                let base = if c.st.running { theme::text() } else { paused };
                let col = match bump_t {
                    Some(t) if t < 1.8 => lerp_color(OK, base, ease_out(t / 1.4)),
                    _ => base,
                };
                let timer = ui.label(RichText::new(fmt_hms(rem)).size(58.0).family(FontFamily::Name("bold".into())).color(col));
                if let (Some(t), Some((_, added))) = (bump_t, self.bump) {
                    if t < 1.8 {
                        let k = ease_out(t / 1.8);
                        let alpha = if t < 0.15 { t / 0.15 } else { 1.0 - ((t - 0.15) / 1.65).clamp(0.0, 1.0) };
                        // справа от цифр, плавно всплывает вверх и тает
                        let pos = timer.rect.right_center() + Vec2::new(8.0, 6.0 - 18.0 * k);
                        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("bump"))).text(
                            pos,
                            Align2::LEFT_CENTER,
                            fmt_add(added.round() as i64),
                            FontId::new(22.0, FontFamily::Name("bold".into())),
                            OK.gamma_multiply(alpha),
                        );
                        ui.ctx().request_repaint();
                    }
                }
                let status = if !c.st.running {
                    "на паузе"
                } else if rem <= 0.0 {
                    "время вышло"
                } else {
                    "идёт"
                };
                ui.label(RichText::new(status).color(MUTED));
            });
            ui.add_space(6.0);
            let (label, fill, hover) =
                if c.st.running { ("⏸  Пауза", theme::raised(29), theme::raised(41)) } else { ("▶  Старт", theme::accent(), theme::accent_hi()) };
            if big_button(ui, label, fill, hover).clicked() {
                if c.st.running {
                    c.pause()
                } else {
                    c.start()
                }
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (t, name) in [
                    (Tab::Timer, "Таймер"),
                    (Tab::Services, "Сервисы"),
                    (Tab::Twitch, "Twitch"),
                    (Tab::Rules, "Правила"),
                    (Tab::Look, "Вид в OBS"),
                    (Tab::Donations, "Донаты"),
                    (Tab::Stats, "Статистика"),
                    (Tab::Program, "Программа"),
                ] {
                    ui.selectable_value(&mut self.tab, t, name);
                }
            });
            ui.add_space(4.0);
        });

        // уведомление: всплывает снизу, плавно появляется и тает
        if let Some((msg, at)) = &self.toast {
            let t = at.elapsed().as_secs_f32();
            const LIFE: f32 = 2.2;
            if t < LIFE {
                let appear = ease_out(t / 0.22);
                let alpha = if t > LIFE - 0.4 { (LIFE - t) / 0.4 } else { appear };
                let msg = msg.clone();
                egui::Area::new(egui::Id::new("toast"))
                    .order(egui::Order::Foreground)
                    .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -18.0 + 12.0 * (1.0 - appear)))
                    .interactable(false)
                    .show(ctx, |ui| {
                        ui.set_opacity(alpha);
                        egui::Frame::none()
                            .fill(theme::raised(15))
                            .stroke(Stroke::new(1.0_f32, theme::raised(37)))
                            .rounding(20.0)
                            .inner_margin(egui::Margin::symmetric(16.0, 8.0))
                            .shadow(egui::epaint::Shadow { offset: Vec2::new(0.0, 4.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(90) })
                            .show(ui, |ui| ui.label(RichText::new(msg).color(OK)));
                    });
                ctx.request_repaint();
            } else {
                self.toast = None;
            }
        }

        // смена вкладки — содержимое мягко проявляется и чуть съезжает на место
        if self.shown_tab != self.tab {
            self.shown_tab = self.tab;
            self.tab_since = Instant::now();
        }
        let fade = ease_out(self.tab_since.elapsed().as_secs_f32() / 0.22);
        if fade < 1.0 {
            ctx.request_repaint();
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.set_opacity(0.25 + 0.75 * fade);
            ui.add_space(6.0 * (1.0 - fade));
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| match self.tab {
                Tab::Timer => self.ui_timer(ui, &mut c),
                Tab::Services => self.ui_services(ui, &mut c),
                Tab::Twitch => self.ui_twitch(ui, &mut c),
                Tab::Rules => self.ui_rules(ui, &mut c),
                Tab::Look => self.ui_look(ui, &mut c),
                Tab::Donations => self.ui_donations(ui, &mut c),
                Tab::Stats => self.ui_stats(ui, &mut c),
                Tab::Program => self.ui_program(ui, &mut c),
            });
        });

        // настройки сохраняются сами через полсекунды после изменения — OBS подхватит
        if c.cfg != before {
            self.dirty_since = Some(Instant::now());
        }
        if c.cfg.hotkeys != before.hotkeys {
            self.hk.reload();
        }
        if self.tab != Tab::Timer {
            self.stop_capture();
        }
        if let Some(t) = self.dirty_since {
            if t.elapsed() > Duration::from_millis(400) {
                c.save_config();
                self.dirty_since = None;
            }
        }
    }
}

impl App {
    fn ui_timer(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        section(ui, "ДОБАВИТЬ / УБРАТЬ ВРЕМЯ");
        ui.horizontal_wrapped(|ui| {
            for (l, s) in [("+1 мин", 60.0), ("+5 мин", 300.0), ("+10 мин", 600.0), ("+1 ч", 3600.0)] {
                if ui.button(l).clicked() {
                    c.add_time(s, None);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (l, s) in [("−1 мин", -60.0), ("−5 мин", -300.0), ("−1 ч", -3600.0)] {
                if ui.button(l).clicked() {
                    c.add_time(s, None);
                }
            }
        });

        section(ui, "УСТАНОВИТЬ ВРЕМЯ");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut self.set_h).range(0..=999));
            ui.label("ч");
            ui.add(egui::DragValue::new(&mut self.set_m).range(0..=59));
            ui.label("мин");
            if ui.button("Установить").clicked() {
                c.set_remaining((self.set_h * 3600 + self.set_m * 60) as f64);
                c.save_state();
                self.toast("Время установлено");
            }
        });
        ui.horizontal(|ui| {
            if !self.confirm_reset {
                if ui.button("Сброс…").clicked() {
                    self.confirm_reset = true;
                }
            } else {
                ui.label(RichText::new(format!(
                    "Остановить таймер, поставить {} и очистить список донатов?",
                    fmt_hms((self.set_h * 3600 + self.set_m * 60) as f64)
                ))
                .color(WARN));
                if ui.button("Да").clicked() {
                    c.reset((self.set_h * 3600 + self.set_m * 60) as f64);
                    self.confirm_reset = false;
                }
                if ui.button("Нет").clicked() {
                    self.confirm_reset = false;
                }
            }
        });
        if c.st.total_added > 0.0 {
            hint(ui, &format!("Всего добавлено донатами и кнопками: {}", fmt_hms(c.st.total_added)));
        }

        self.ui_hotkeys(ui, c);

        section(ui, "ПРОВЕРКА");
        // все элементы строки одной высоты и по центру
        ui.horizontal(|ui| {
            const H: f32 = 30.0;
            ui.spacing_mut().interact_size.y = H;
            ui.add_sized(
                [150.0, H],
                egui::TextEdit::singleline(&mut self.test_name).hint_text("имя").vertical_align(egui::Align::Center),
            );
            ui.add_sized([80.0, H], egui::DragValue::new(&mut self.test_amount).range(0.0..=1_000_000.0).speed(10.0));
            egui::ComboBox::from_id_salt("test_cur").selected_text(self.test_cur.clone()).width(70.0).show_ui(ui, |ui| {
                for (cur, _) in CURRENCIES {
                    ui.selectable_value(&mut self.test_cur, cur.to_string(), *cur);
                }
            });
            if ui.add_sized([ui.available_width().min(150.0), H], egui::Button::new("Тестовый донат")).clicked() {
                let (n, a, cur) = (self.test_name.clone(), self.test_amount, self.test_cur.clone());
                c.handle_donation("Тест", &n, a, &cur, "");
                self.toast("Тестовый донат добавлен");
            }
        });
        hint(ui, "Добавит время по правилам и покажет анимацию в OBS.");
    }

    fn ui_services(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        hint(ui, "Подключи один или несколько сервисов — донаты со всех добавляют время в один таймер.");
        for i in 0..services::COUNT {
            let info = &services::SERVICES[i];
            ui.add_space(6.0);
            egui::Frame::group(ui.style()).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let st = c.status[i].clone();
                let mut poke = false;
                ui.horizontal(|ui| {
                    badge(ui, info, 34.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(info.name).size(17.0).strong());
                        if ui.link(RichText::new(info.site.trim_start_matches("https://")).size(12.0)).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(info.site));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.checkbox(&mut c.cfg.svc_mut(i).enabled, "включён").changed() {
                            poke = true;
                        }
                    });
                });
                ui.add_space(2.0);
                if i == services::DONATIONALERTS {
                    poke |= self.ui_da(ui, c);
                } else {
                    let svc = c.cfg.svc_mut(i);
                    let has = !svc.token.trim().is_empty();
                    let hint_text = if has {
                        let t = svc.token.trim();
                        let tail: String = t.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
                        format!("ключ сохранён (…{tail}) — вставь новый, чтобы заменить")
                    } else {
                        info.token_label.to_string()
                    };
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.tokens[i])
                                .password(true)
                                .hint_text(hint_text)
                                .desired_width(ui.available_width() - 110.0),
                        );
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.button("Сохранить").clicked() || enter) && !self.tokens[i].trim().is_empty() {
                            svc.token = self.tokens[i].trim().to_string();
                            svc.enabled = true;
                            self.tokens[i].clear();
                            poke = true;
                        }
                    });
                    if i == services::MONOBANK {
                        ui.horizontal(|ui| {
                            ui.label("Банка:");
                            let r = ui.add(egui::TextEdit::singleline(&mut svc.account).hint_text("название (пусто = первая банка)").desired_width(220.0));
                            if r.lost_focus() {
                                poke = true;
                            }
                        });
                    }
                    if has && ui.small_button("Удалить ключ").clicked() {
                        svc.token.clear();
                        svc.enabled = false;
                        poke = true;
                    }
                }
                let svc = c.cfg.svc(i);
                let (enabled, has) = (svc.enabled, !svc.token.trim().is_empty());
                let (col, text) = if !enabled {
                    (MUTED, "выключен".to_string())
                } else if !has {
                    (WARN, if i == services::DONATIONALERTS { "нужно войти".to_string() } else { "нужен ключ".to_string() })
                } else if poke {
                    (MUTED, "подключаюсь…".to_string())
                } else {
                    match st.ok {
                        Some(true) => (
                            OK,
                            format!(
                                "подключён{} · проверено {}{}",
                                if st.detail.is_empty() { String::new() } else { format!(" ({})", st.detail) },
                                ago(st.last),
                                if st.count > 0 { format!(" · новых донатов: {}", st.count) } else { String::new() }
                            ),
                        ),
                        Some(false) => (ERR, format!("ошибка: {}", st.error)),
                        None => (MUTED, "подключаюсь…".to_string()),
                    }
                };
                ui.label(RichText::new(format!("● {text}")).color(col));
                hint(ui, info.help);
                if poke {
                    c.status[i] = Default::default();
                    c.poke[i] = true;
                    c.save_config();
                    self.toast("Сохранено");
                }
            });
        }
        ui.add_space(6.0);
        hint(ui, "Донаты, сделанные до подключения, не считаются — время добавляют только новые. Валюту каждого доната программа берёт из сервиса, а время считает по вкладке «Правила».");
    }

    /// DonationAlerts: своё приложение + вход через браузер. Возвращает true, если что-то поменялось.
    fn ui_da(&mut self, ui: &mut egui::Ui, c: &mut Core) -> bool {
        let mut poke = false;
        let redirect = net::da_redirect(self.port);
        let logged = !c.cfg.donationalerts.token.trim().is_empty();
        let s = &mut c.cfg.donationalerts;
        if !logged || self.da_setup {
            hint(ui, "1. Открой donationalerts.com/application/clients → «Создать приложение».");
            ui.horizontal_wrapped(|ui| {
                hint(ui, "2. Название любое, в поле «URL перенаправления» вставь:");
                ui.label(RichText::new(&redirect).monospace().color(theme::text()));
                if ui.small_button("копировать").clicked() {
                    win::copy_to_clipboard(&redirect);
                    self.toast("Скопировано");
                }
            });
            if ui.small_button("Открыть страницу приложений DonationAlerts").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab("https://www.donationalerts.com/application/clients"));
            }
            hint(ui, "3. Скопируй сюда «ID приложения» и «API ключ», затем нажми «Войти».");
            egui::Grid::new("da_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("ID приложения");
                ui.add(egui::TextEdit::singleline(&mut s.client_id).desired_width(240.0));
                ui.end_row();
                ui.label("API ключ");
                ui.add(egui::TextEdit::singleline(&mut s.client_secret).password(true).desired_width(240.0));
                ui.end_row();
            });
        }
        let ready = !s.client_id.trim().is_empty() && !s.client_secret.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            let label = if logged { "Войти заново" } else { "Войти через DonationAlerts" };
            if ui.add_enabled(ready, egui::Button::new(RichText::new(label).strong())).clicked() {
                let state = format!("{:x}{:x}", now().to_bits(), std::process::id());
                c.da_state = state.clone();
                let url = net::da_auth_url(&c.cfg.donationalerts.client_id, self.port, &state);
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                self.da_setup = false;
                self.toast("Открыл браузер — разреши доступ");
            }
            let s = &mut c.cfg.donationalerts;
            if logged {
                if ui.small_button(if self.da_setup { "скрыть настройки" } else { "настройки приложения" }).clicked() {
                    self.da_setup = !self.da_setup;
                }
                if ui.small_button("Выйти").clicked() {
                    s.token.clear();
                    s.refresh_token.clear();
                    s.expires_at = 0.0;
                    s.enabled = false;
                    poke = true;
                }
            }
        });
        poke
    }
    fn ui_twitch(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        use crate::core::TwEvent;
        let mut test: Option<TwEvent> = None;

        // --- подключение к каналу
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                badge(ui, &services::TWITCH, 34.0);
                ui.label(RichText::new("Twitch").size(17.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut c.cfg.twitch.enabled, "включён");
                });
            });
            ui.horizontal(|ui| {
                ui.label("Канал");
                ui.add(
                    egui::TextEdit::singleline(&mut c.cfg.twitch.channel)
                        .hint_text("логин канала или ссылка twitch.tv/…")
                        .desired_width(ui.available_width()),
                );
            });
            let st = c.tw_status[0].clone();
            let t = &c.cfg.twitch;
            let (col, text) = if !t.enabled {
                (MUTED, "выключен".to_string())
            } else if t.channel.trim().is_empty() {
                (WARN, "впиши логин канала".to_string())
            } else {
                match st.ok {
                    Some(true) => (OK, format!("чат канала подключён (#{})", st.detail)),
                    Some(false) => (ERR, format!("ошибка: {}", st.error)),
                    None => (MUTED, "подключаюсь к чату…".to_string()),
                }
            };
            ui.label(RichText::new(format!("● {text}")).color(col));
            hint(ui, "Подписки, подарки, Prime, рейды и биты читаются из чата канала — входить не нужно, достаточно логина канала.");
        });

        let logged = !c.cfg.twitch.token.trim().is_empty();
        let t = &mut c.cfg.twitch;

        section(ui, "ПОДПИСКИ");
        if tw_row(ui, &mut t.sub_paid, "Платные подписки", " сек", "за подписку (новую и продление)", |_| {}) {
            test = Some(TwEvent::PaidSub { tier: "1000".into(), months: 1 });
        }
        if tw_row(ui, &mut t.sub_gift, "Подарочные подписки", " сек", "за каждую подаренную подписку", |_| {}) {
            test = Some(TwEvent::Gift { to: "Счастливчик".into() });
        }
        if tw_row(ui, &mut t.gift_upgrade, "Продление подарочной подписки", " сек", "зритель сам продлил подаренную ему подписку", |_| {}) {
            test = Some(TwEvent::GiftUpgrade);
        }
        if tw_row(ui, &mut t.sub_prime, "Подписки Prime", " сек", "за подписку Prime Gaming", |_| {}) {
            test = Some(TwEvent::Prime { months: 1 });
        }
        let login_note = if logged { "" } else { " · нужен вход через Twitch (внизу)" };
        if tw_row(ui, &mut t.follow, "Бесплатные подписчики (фолловеры)", " сек", &format!("за каждого нового фолловера{login_note}"), |_| {}) {
            test = Some(TwEvent::Follow);
        }

        section(ui, "РЕЙДЫ");
        let raid_min = &mut t.raid_min;
        let raid_s = t.raid.seconds;
        if tw_row(ui, &mut t.raid, "Продлевать за рейды", " сек", "за каждого зрителя рейда", |ui| {
            ui.horizontal(|ui| {
                ui.label("Минимум зрителей в рейде");
                ui.add(egui::DragValue::new(raid_min).range(0.0..=100_000.0).speed(1.0).suffix(" зрит."));
            });
            hint(ui, &format!("Рейд на {} зрителей продлит стрим на {}", *raid_min as u64, fmt_add((raid_s * *raid_min).round() as i64)));
        }) {
            test = Some(TwEvent::Raid { viewers: (t.raid_min as u64).max(10) });
        }

        section(ui, "БИТЫ");
        let bits_per = &mut t.bits_per;
        if tw_row(ui, &mut t.bits, "Продлевать за биты", " сек", "", |ui| {
            ui.horizontal(|ui| {
                ui.label("за каждые");
                ui.add(egui::DragValue::new(bits_per).range(1.0..=100_000.0).speed(1.0).suffix(" битов"));
                hint(ui, "(считается пропорционально)");
            });
        }) {
            test = Some(TwEvent::Bits { bits: t.bits_per.max(1.0) as u64 });
        }

        section(ui, "БАЛЛЫ КАНАЛА");
        let reward = &mut t.points_reward;
        if tw_row(ui, &mut t.points, "Продлевать за награду за баллы", " сек", &format!("за каждую активацию награды{login_note}"), |ui| {
            ui.horizontal(|ui| {
                ui.label("Награда");
                ui.add(egui::TextEdit::singleline(reward).hint_text("название (пусто = любая награда)").desired_width(ui.available_width()));
            });
        }) {
            let r = if t.points_reward.trim().is_empty() { "Продлить стрим".to_string() } else { t.points_reward.clone() };
            test = Some(TwEvent::Points { reward: r, cost: 1000 });
        }

        // --- вход (нужен только для фолловеров и баллов)
        section(ui, "ВХОД ЧЕРЕЗ TWITCH (ДЛЯ ФОЛЛОВЕРОВ И БАЛЛОВ)");
        egui::Frame::group(ui.style()).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let redirect = twitch::redirect(self.port);
            if !logged || self.tw_setup {
                hint(ui, "1. Открой dev.twitch.tv/console → «Register Your Application».");
                ui.horizontal_wrapped(|ui| {
                    hint(ui, "2. Название любое, категория любая, в «OAuth Redirect URLs» вставь:");
                    ui.label(RichText::new(&redirect).monospace().color(theme::text()));
                    if ui.small_button("копировать").clicked() {
                        win::copy_to_clipboard(&redirect);
                        self.toast("Скопировано");
                    }
                });
                if ui.small_button("Открыть консоль разработчика Twitch").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab("https://dev.twitch.tv/console/apps/create"));
                }
                hint(ui, "3. Скопируй сюда «Client ID» приложения и нажми «Войти». Входи аккаунтом своего канала.");
                ui.horizontal(|ui| {
                    ui.label("Client ID");
                    ui.add(egui::TextEdit::singleline(&mut c.cfg.twitch.client_id).desired_width(ui.available_width()));
                });
            }
            let ready = !c.cfg.twitch.client_id.trim().is_empty();
            ui.horizontal_wrapped(|ui| {
                let label = if logged { "Войти заново" } else { "Войти через Twitch" };
                if ui.add_enabled(ready, egui::Button::new(RichText::new(label).strong())).clicked() {
                    let state = format!("{:x}{:x}", now().to_bits(), std::process::id());
                    c.tw_state = state.clone();
                    ui.ctx().open_url(egui::OpenUrl::new_tab(twitch::auth_url(&c.cfg.twitch.client_id, self.port, &state)));
                    self.tw_setup = false;
                    self.toast("Открыл браузер — разреши доступ");
                }
                if logged {
                    if ui.small_button(if self.tw_setup { "скрыть настройки" } else { "настройки приложения" }).clicked() {
                        self.tw_setup = !self.tw_setup;
                    }
                    if ui.small_button("Выйти").clicked() {
                        let t = &mut c.cfg.twitch;
                        t.token.clear();
                        t.token_login.clear();
                        t.token_expires = 0.0;
                        c.tw_poke = true;
                    }
                }
            });
            let st = c.tw_status[1].clone();
            let t = &c.cfg.twitch;
            let (col, text) = if !logged {
                (MUTED, "не выполнен — фолловеры и баллы не считаются".to_string())
            } else if !t.follow.on && !t.points.on {
                (MUTED, format!("вход: {} · включи фолловеров или баллы выше", t.token_login))
            } else if !t.enabled {
                (MUTED, "Twitch выключен".to_string())
            } else {
                match st.ok {
                    Some(true) => (OK, format!("фолловеры и баллы подключены ({})", st.detail)),
                    Some(false) => (ERR, format!("ошибка: {}", st.error)),
                    None => (MUTED, "подключаюсь…".to_string()),
                }
            };
            ui.label(RichText::new(format!("● {text}")).color(col));
            if logged && t.token_expires > 0.0 && t.token_expires - now() < 7.0 * 86400.0 {
                hint(ui, "Вход скоро истечёт (Twitch даёт его примерно на 2 месяца) — нажми «Войти заново».");
            }
        });

        if let Some(ev) = test {
            c.handle_twitch(&ev, "Тестовый зритель", true);
            self.toast("Тест: время добавлено");
        }
        ui.add_space(6.0);
        hint(ui, "«проверить» добавляет время по правилу (даже выключенному) и показывает анимацию в OBS. Множитель со вкладки «Правила» действует и здесь.");
    }

    fn ui_rules(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        section(ui, "СКОЛЬКО ВРЕМЕНИ ЗА ДОНАТ");
        egui::Grid::new("rates").num_columns(5).spacing([8.0, 8.0]).show(ui, |ui| {
            for (cur, s) in CURRENCIES {
                let r = c.cfg.rates.entry(cur.to_string()).or_default();
                ui.label("За каждые");
                ui.add(egui::DragValue::new(&mut r.amount).range(0.01..=1_000_000.0).speed(1.0).suffix(format!(" {s}")));
                ui.label("→");
                ui.add(egui::DragValue::new(&mut r.seconds).range(0.0..=86_400.0).speed(1.0).suffix(" сек"));
                ui.label(RichText::new(format!("= {}/мин", (r.amount * 60.0 / r.seconds.max(0.001) * 100.0).round() / 100.0)).color(MUTED).size(12.5));
                ui.end_row();
            }
        });
        if let Some(s) = c.seconds_for(250.0, "RUB") {
            hint(ui, &format!("Пример: донат 250 ₽ добавит {}. Время считается пропорционально.", fmt_add(s.round() as i64)));
        }

        section(ui, "МНОЖИТЕЛЬ («СЧАСТЛИВЫЙ ЧАС»)");
        ui.horizontal(|ui| {
            for m in [1.0, 1.5, 2.0, 3.0] {
                ui.selectable_value(&mut c.cfg.multiplier, m, format!("x{m}"));
            }
        });

        section(ui, "ПОТОЛОК ТАЙМЕРА");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut c.cfg.max_hours).range(0.0..=10_000.0).speed(0.5).suffix(" ч"));
            hint(ui, "0 = без ограничения");
        });
    }

    fn ui_look(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        section(ui, "ССЫЛКА ДЛЯ OBS");
        let url = overlay_url(self.port);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&url).monospace());
            if ui.button("Копировать").clicked() {
                ui.output_mut(|o| o.copied_text = url.clone());
                self.toast("Ссылка скопирована");
            }
        });
        hint(ui, "OBS → Источники → «+» → Браузер → вставь ссылку. Ширина 1000, высота 400. Изменения ниже появляются в OBS сразу.");

        section(ui, "ПРЕДПРОСМОТР (ПРИМЕРНО)");
        preview(ui, &c.cfg.overlay, &fmt_hms(c.remaining()));
        hint(ui, "Точный шрифт виден только в OBS — здесь цвета, обводка, тень и подложка.");

        section(ui, "ГОТОВЫЕ СТИЛИ");
        let list = self.presets.lock().unwrap().clone();
        ui.horizontal_wrapped(|ui| {
            for p in &list {
                if ui.button(&p.name).clicked() {
                    presets::apply(&mut c.cfg.overlay, &p.style);
                    self.toast(&format!("Стиль «{}»", p.name));
                }
            }
        });
        hint(ui, "Новые стили приходят сами с GitHub — обновлять программу не нужно.");

        section(ui, "МОИ СТИЛИ");
        if c.cfg.my_styles.is_empty() {
            hint(ui, "Настрой вид как нравится и сохрани — стиль останется у тебя в программе.");
        }
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, p) in c.cfg.my_styles.iter().enumerate() {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui.button(&p.name).clicked() {
                        presets::apply(&mut c.cfg.overlay, &p.style);
                        self.toast(&format!("Стиль «{}»", p.name));
                    }
                    if ui.small_button("✕").on_hover_text("Удалить стиль").clicked() {
                        remove = Some(i);
                    }
                });
                ui.add_space(6.0);
            }
        });
        if let Some(i) = remove {
            let n = c.cfg.my_styles.remove(i).name;
            self.toast(&format!("Стиль «{n}» удалён"));
        }
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.style_name).hint_text("название стиля").desired_width(200.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("💾  Сохранить текущий").clicked() || enter) && !self.style_name.trim().is_empty() {
                let name: String = self.style_name.trim().chars().take(40).collect();
                let style = presets::capture(&c.cfg.overlay);
                match c.cfg.my_styles.iter_mut().find(|p| p.name == name) {
                    Some(p) => p.style = style,
                    None => c.cfg.my_styles.push(presets::Preset { name: name.clone(), style }),
                }
                self.style_name.clear();
                self.toast(&format!("Стиль «{name}» сохранён"));
            }
        });
        hint(ui, "Свои стили хранятся только на этом компьютере (в config.json) и никуда не отправляются.");

        let ov = &mut c.cfg.overlay;

        section(ui, "ШРИФТ");
        egui::Grid::new("font").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Шрифт");
            ui.horizontal(|ui| {
                let custom = !FONTS.contains(&ov.font_family.as_str());
                let shown = if custom { "Свой шрифт…".to_string() } else { ov.font_family.clone() };
                egui::ComboBox::from_id_salt("font").selected_text(shown).width(170.0).show_ui(ui, |ui| {
                    for f in FONTS {
                        if ui.selectable_label(ov.font_family == *f, *f).clicked() {
                            ov.font_family = f.to_string();
                        }
                    }
                    ui.separator();
                    if ui.selectable_label(custom, "Свой шрифт из Windows…").clicked() && !custom {
                        ov.font_family = "Impact".into();
                    }
                });
                if custom {
                    ui.add(egui::TextEdit::singleline(&mut ov.font_family).desired_width(130.0).hint_text("напр. Impact"));
                }
            });
            ui.end_row();

            ui.label("Толщина");
            egui::ComboBox::from_id_salt("weight").selected_text(format!("{}", ov.font_weight)).show_ui(ui, |ui| {
                for (w, n) in [(400.0, "Обычный"), (500.0, "Средний"), (700.0, "Жирный"), (800.0, "Очень жирный"), (900.0, "Максимальный")] {
                    ui.selectable_value(&mut ov.font_weight, w, format!("{n} ({w})"));
                }
            });
            ui.end_row();

            ui.label("Размер");
            ui.add(egui::Slider::new(&mut ov.font_size, 30.0..=300.0).suffix(" px").integer());
            ui.end_row();

            ui.label("Между цифрами");
            ui.add(egui::Slider::new(&mut ov.letter_spacing, -10.0..=30.0).suffix(" px").integer());
            ui.end_row();

            ui.label("Формат");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut ov.format, "hms".to_string(), "01:05:00");
                ui.selectable_value(&mut ov.format, "auto".to_string(), "05:00 (без часов)");
            });
            ui.end_row();

            ui.label("");
            ui.checkbox(&mut ov.italic, "курсив");
            ui.end_row();
        });

        section(ui, "ЦВЕТ");
        egui::Grid::new("color").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Текст");
            color_edit(ui, &mut ov.color);
            ui.end_row();
            ui.checkbox(&mut ov.gradient, "градиент до");
            color_edit(ui, &mut ov.color2);
            ui.end_row();
            ui.label("Акцент (+время, донаты)");
            color_edit(ui, &mut ov.accent);
            ui.end_row();
        });

        section(ui, "ОБВОДКА");
        egui::Grid::new("outline").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Толщина (0 = нет)");
            ui.add(egui::Slider::new(&mut ov.outline_width, 0.0..=15.0).suffix(" px").integer());
            ui.end_row();
            ui.label("Цвет");
            color_edit(ui, &mut ov.outline_color);
            ui.end_row();
        });

        section(ui, "ТЕНЬ");
        egui::Grid::new("shadow").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.checkbox(&mut ov.shadow, "тень");
            color_edit(ui, &mut ov.shadow_color);
            ui.end_row();
            ui.label("Размытие");
            ui.add(egui::Slider::new(&mut ov.shadow_blur, 0.0..=40.0).integer());
            ui.end_row();
            ui.label("Сдвиг вниз");
            ui.add(egui::Slider::new(&mut ov.shadow_y, -20.0..=30.0).integer());
            ui.end_row();
        });

        section(ui, "СВЕЧЕНИЕ");
        egui::Grid::new("glow").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.checkbox(&mut ov.glow, "неоновое свечение");
            color_edit(ui, &mut ov.glow_color);
            ui.end_row();
            ui.label("Сила");
            ui.add(egui::Slider::new(&mut ov.glow_size, 2.0..=60.0).integer());
            ui.end_row();
        });

        section(ui, "ПОДЛОЖКА");
        egui::Grid::new("bg").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.checkbox(&mut ov.bg, "плашка под таймером");
            color_edit(ui, &mut ov.bg_color);
            ui.end_row();
            ui.label("Непрозрачность");
            ui.add(egui::Slider::new(&mut ov.bg_opacity, 0.0..=100.0).suffix(" %").integer());
            ui.end_row();
            ui.label("Скругление");
            ui.add(egui::Slider::new(&mut ov.bg_radius, 0.0..=80.0).integer());
            ui.end_row();
        });

        section(ui, "ЗАГОЛОВОК");
        egui::Grid::new("title").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Заголовок над таймером");
            ui.add(egui::TextEdit::singleline(&mut ov.title).hint_text("например: 80₽ = +1 минута"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut ov.title_custom, "свой вид заголовка (иначе — как у таймера)");
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut ov.title_upper, "ЗАГЛАВНЫМИ БУКВАМИ");
            ui.end_row();
            if ov.title_custom {
                ui.label("Шрифт");
                ui.horizontal(|ui| {
                    let same = ov.title_font.trim().is_empty();
                    let custom = !same && !FONTS.contains(&ov.title_font.as_str());
                    let shown = if same { "Как у таймера".to_string() } else if custom { "Свой шрифт…".to_string() } else { ov.title_font.clone() };
                    egui::ComboBox::from_id_salt("title_font").selected_text(shown).width(170.0).show_ui(ui, |ui| {
                        if ui.selectable_label(same, "Как у таймера").clicked() {
                            ov.title_font.clear();
                        }
                        for f in FONTS {
                            if ui.selectable_label(ov.title_font == *f, *f).clicked() {
                                ov.title_font = f.to_string();
                            }
                        }
                        ui.separator();
                        if ui.selectable_label(custom, "Свой шрифт из Windows…").clicked() && !custom {
                            ov.title_font = "Impact".into();
                        }
                    });
                    if custom {
                        ui.add(egui::TextEdit::singleline(&mut ov.title_font).desired_width(130.0).hint_text("напр. Impact"));
                    }
                });
                ui.end_row();

                ui.label("Толщина");
                egui::ComboBox::from_id_salt("title_weight").selected_text(format!("{}", ov.title_weight)).show_ui(ui, |ui| {
                    for (w, n) in [(400.0, "Обычный"), (500.0, "Средний"), (700.0, "Жирный"), (800.0, "Очень жирный"), (900.0, "Максимальный")] {
                        ui.selectable_value(&mut ov.title_weight, w, format!("{n} ({w})"));
                    }
                });
                ui.end_row();

                ui.label("Размер");
                ui.add(egui::Slider::new(&mut ov.title_size, 10.0..=100.0).suffix(" % от таймера").integer());
                ui.end_row();
                ui.label("Между буквами");
                ui.add(egui::Slider::new(&mut ov.title_letter_spacing, -5.0..=30.0).suffix(" px").integer());
                ui.end_row();
                ui.label("Отступ до таймера");
                ui.add(egui::Slider::new(&mut ov.title_gap, -30.0..=60.0).suffix(" px").integer());
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut ov.title_italic, "курсив");
                ui.end_row();

                ui.label("Цвет");
                color_edit(ui, &mut ov.title_color);
                ui.end_row();
                ui.checkbox(&mut ov.title_gradient, "градиент до");
                color_edit(ui, &mut ov.title_color2);
                ui.end_row();

                ui.label("Обводка (0 = нет)");
                ui.add(egui::Slider::new(&mut ov.title_outline_width, 0.0..=10.0).suffix(" px").integer());
                ui.end_row();
                ui.label("Цвет обводки");
                color_edit(ui, &mut ov.title_outline_color);
                ui.end_row();

                ui.checkbox(&mut ov.title_glow, "свечение");
                color_edit(ui, &mut ov.title_glow_color);
                ui.end_row();
                ui.label("Сила свечения");
                ui.add(egui::Slider::new(&mut ov.title_glow_size, 2.0..=40.0).integer());
                ui.end_row();
            }
        });
        if ov.title_custom {
            hint(ui, "Тень берётся из раздела «Тень» таймера.");
        }

        section(ui, "ТЕКСТЫ");
        egui::Grid::new("texts").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Когда время вышло");
            ui.text_edit_singleline(&mut ov.end_text);
            ui.end_row();
        });
        ui.checkbox(&mut ov.show_popups, "показывать донаты под таймером");
        ui.add_space(10.0);
    }

    fn ui_donations(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        section(ui, "ПОСЛЕДНИЕ ДОНАТЫ");
        if c.st.log.is_empty() {
            hint(ui, "Пока пусто.");
            return;
        }
        for e in &c.st.log {
            ui.horizontal_wrapped(|ui| {
                if let Some(info) = services::by_name(&e.source) {
                    badge(ui, info, 20.0);
                }
                ui.label(RichText::new(fmt_add(e.seconds)).color(theme::accent()).strong());
                ui.label(RichText::new(&e.name).strong());
                if e.label.is_empty() {
                    ui.label(format!("· {} {}", (e.amount * 100.0).round() / 100.0, sym(&e.currency)));
                } else {
                    ui.label(format!("· {}", e.label));
                }
                ui.label(RichText::new(format!("{} · {}", e.source, ago(e.ts))).color(MUTED).size(12.5));
            });
            if !e.message.is_empty() {
                hint(ui, &e.message);
            }
            ui.separator();
        }
        if ui.button("Очистить список").clicked() {
            c.st.log.clear();
            c.save_state();
        }
    }

    fn ui_stats(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        let rep = stats::report(&c.st.stats, &c.cfg.stats);
        let base = c.cfg.stats.base.clone();
        let bs = sym(&base).to_string();
        let s = c.st.stats.clone();

        ui.add_space(6.0);
        hint(ui, &format!("Считается с начала донатона ({}). Тестовые донаты и кнопки «проверить» не входят.", ago(s.since)));
        ui.add_space(4.0);

        // --- главные цифры
        ui.columns(3, |cols| {
            let card = |ui: &mut egui::Ui, title: &str, value: String, sub: String, col: Color32| {
                egui::Frame::group(ui.style()).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(title).size(12.5).color(MUTED));
                    ui.label(RichText::new(value).size(22.0).family(FontFamily::Name("bold".into())).color(col));
                    ui.label(RichText::new(sub).size(12.0).color(MUTED));
                });
            };
            card(&mut cols[0], "Собрано", format!("{} {bs}", fmt_money(rep.gross)), "до комиссий".into(), theme::text());
            card(&mut cols[1], "На руки", format!("{} {bs}", fmt_money(rep.net)), format!("комиссии −{} {bs}", fmt_money(rep.gross - rep.net)), OK);
            let avg = if rep.count > 0 { rep.gross / rep.count as f64 } else { 0.0 };
            card(&mut cols[2], "Донатов", rep.count.to_string(), format!("в среднем {} {bs}", fmt_money(avg)), theme::accent());
        });
        if !rep.no_rate.is_empty() {
            ui.label(RichText::new(format!("Нет курса для: {} — эти суммы не вошли в «итого». Задай курс внизу.", rep.no_rate.join(", "))).color(WARN));
        }

        // --- по сервисам
        section(ui, "ПО СЕРВИСАМ");
        if rep.rows.is_empty() {
            hint(ui, "Донатов пока нет.");
        } else {
            egui::Grid::new("stats_rows").num_columns(5).spacing([12.0, 8.0]).striped(true).show(ui, |ui| {
                for h in ["Сервис", "Донатов", "Сумма", "Комиссия", "На руки"] {
                    ui.label(RichText::new(h).size(12.5).color(MUTED));
                }
                ui.end_row();
                for r in &rep.rows {
                    ui.horizontal(|ui| {
                        if let Some(info) = services::by_name(&r.source) {
                            badge(ui, info, 20.0);
                        }
                        ui.label(&r.source);
                    });
                    ui.label(r.money.count.to_string());
                    ui.label(format!("{} {}", fmt_money(r.money.sum), sym(&r.currency)));
                    let fee = c.cfg.stats.fees.entry(r.source.clone()).or_insert(0.0);
                    ui.add(egui::DragValue::new(fee).range(0.0..=100.0).speed(0.1).max_decimals(1).suffix(" %"));
                    ui.label(RichText::new(format!("{} {}", fmt_money(r.net), sym(&r.currency))).color(OK));
                    ui.end_row();
                }
            });
            hint(ui, "Комиссии стоят примерные — поправь под свои тарифы (смотри в кабинете сервиса). Самый крупный донат по каждому сервису — в отчёте.");
        }

        // --- Twitch
        let g = |k: &str| s.twitch.get(k).copied().unwrap_or(0);
        if !s.twitch.is_empty() {
            section(ui, "TWITCH");
            egui::Grid::new("stats_tw").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                for (label, v) in [
                    ("Платные подписки", g("sub").to_string()),
                    ("Подписки Prime", g("prime").to_string()),
                    ("Подарочные подписки", g("gift").to_string()),
                    ("Продления подарочных", g("upgrade").to_string()),
                    ("Фолловеры", g("follow").to_string()),
                    ("Рейды", format!("{} (зрителей: {})", g("raid"), g("raid_viewers"))),
                    ("Биты", format!("{} (≈ ${})", g("bits"), fmt_money(rep.bits_usd))),
                    ("Награды за баллы", g("points").to_string()),
                ] {
                    ui.label(label);
                    ui.label(RichText::new(v).strong());
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                ui.label(format!("Подписки всего: {} · доход ≈ ${}", rep.subs, fmt_money(rep.subs_usd)));
                hint(ui, "за одну:");
                ui.add(egui::DragValue::new(&mut c.cfg.stats.sub_usd).range(0.0..=100.0).speed(0.05).prefix("$"));
            });
            hint(ui, "Доход Twitch — оценка: зависит от твоего договора и страны зрителя. Биты считаются по $0.01.");
        }

        // --- топ
        if !rep.top.is_empty() {
            section(ui, "ТОП ДОНАТЕРОВ");
            for (i, (name, sum)) in rep.top.iter().enumerate() {
                ui.horizontal(|ui| {
                    // золото, серебро, бронза — цветом места (эмодзи-медалей нет в шрифте)
                    let place = match i {
                        0 => Color32::from_rgb(232, 196, 104),
                        1 => Color32::from_rgb(196, 202, 214),
                        2 => Color32::from_rgb(214, 150, 102),
                        _ => MUTED,
                    };
                    ui.label(RichText::new(format!("{}.", i + 1)).color(place).strong());
                    ui.label(RichText::new(name).strong().color(if i < 3 { place } else { theme::text() }));
                    ui.label(RichText::new(format!("{} {bs}", fmt_money(*sum))).color(theme::accent()));
                });
            }
        }

        // --- время
        if !s.seconds.is_empty() {
            section(ui, "ДОБАВЛЕНО ВРЕМЕНИ");
            let mut v: Vec<_> = s.seconds.iter().collect();
            v.sort_by(|a, b| b.1.total_cmp(a.1));
            for (src, secs) in v {
                ui.horizontal(|ui| {
                    if let Some(info) = services::by_name(src) {
                        badge(ui, info, 18.0);
                    }
                    ui.label(src);
                    ui.label(RichText::new(fmt_hms(*secs)).strong());
                });
            }
        }

        // --- курсы
        section(ui, "ВАЛЮТА ИТОГО И КУРСЫ");
        ui.horizontal(|ui| {
            ui.label("Считать итого в");
            egui::ComboBox::from_id_salt("stats_base").selected_text(format!("{base} {bs}")).width(90.0).show_ui(ui, |ui| {
                for (cur, sy) in CURRENCIES {
                    ui.selectable_value(&mut c.cfg.stats.base, cur.to_string(), format!("{cur} {sy}"));
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Курс за 1:");
            let mut curs: Vec<String> = CURRENCIES.iter().map(|(c, _)| c.to_string()).collect();
            for r in &rep.no_rate {
                if !curs.contains(r) {
                    curs.push(r.clone());
                }
            }
            for cur in curs.iter().filter(|c| c.as_str() != "RUB") {
                let v = c.cfg.stats.rates.entry(cur.clone()).or_insert(0.0);
                ui.label(format!("{cur}:"));
                ui.add(egui::DragValue::new(v).range(0.0..=1_000_000.0).speed(0.1).max_decimals(2).suffix(" ₽"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut c.cfg.stats.auto_rates, "обновлять курс сам раз в неделю");
            let busy = c.rates_msg == "обновляю…";
            if ui.add_enabled(!busy, egui::Button::new("Обновить сейчас")).clicked() {
                c.rates_msg = "обновляю…".into();
                rates::update_now(&self.core, ui.ctx());
            }
        });
        let info = if c.cfg.stats.rates_at > 0.0 {
            let next = if c.cfg.stats.auto_rates {
                let left = ((c.cfg.stats.rates_at + rates::WEEK - now()) / 86400.0).ceil().max(0.0);
                if left > 0.0 { format!(", следующее — через {left:.0} дн.") } else { ", следующее — скоро".into() }
            } else {
                String::new()
            };
            format!("Курс: {} (обновлён {}){next}", c.cfg.stats.rates_source, ago(c.cfg.stats.rates_at))
        } else {
            "Курсы ещё не обновлялись из интернета — сейчас стоят примерные.".into()
        };
        hint(ui, &info);
        if !c.rates_msg.is_empty() {
            ui.label(RichText::new(format!("Курсы: {}", c.rates_msg)).color(if c.rates_msg == "обновляю…" { MUTED } else { WARN }));
        }
        hint(ui, "Курс можно поправить руками — но при автообновлении он заменится официальным через неделю.");

        // --- кнопки
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button("📋  Скопировать отчёт").clicked() {
                win::copy_to_clipboard(&stats_text(&rep, &s, &c.cfg.stats));
                self.toast("Отчёт скопирован — можно вставить в Telegram/Discord");
            }
            if !self.confirm_stats {
                if ui.button("Обнулить статистику…").clicked() {
                    self.confirm_stats = true;
                }
            }
        });
        if self.confirm_stats {
            ui.label(RichText::new("Обнулить статистику? Таймер и список донатов не тронутся.").color(WARN));
            ui.horizontal(|ui| {
                if ui.button("Да, обнулить").clicked() {
                    c.reset_stats();
                    self.confirm_stats = false;
                }
                if ui.button("Отмена").clicked() {
                    self.confirm_stats = false;
                }
            });
        }
        hint(ui, "«Сброс» таймера на вкладке «Таймер» тоже начинает статистику заново.");
    }

    fn ui_program(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        self.ui_theme(ui, c);

        section(ui, "ОКНО");
        if ui.checkbox(&mut c.cfg.app.show_in_taskbar, "показывать на панели задач").changed() {
            win::set_taskbar(TITLE, c.cfg.app.show_in_taskbar);
        }
        hint(ui, "Если выключить — окна нет на панели задач внизу, программа живёт только в трее у часов. Свернуть или закрыть окно = спрятать в трей.");
        ui.add_space(6.0);
        if ui.checkbox(&mut c.cfg.app.autostart, "запускать вместе с Windows").changed() {
            match win::set_autostart(c.cfg.app.autostart) {
                Ok(_) => self.app_error.clear(),
                Err(e) => {
                    self.app_error = format!("Не удалось изменить автозапуск: {e}");
                    c.cfg.app.autostart = win::autostart_enabled();
                }
            }
        }
        hint(ui, "Таймер сам стартует при включении ПК и сразу прячется в трей — донаты считаются, даже если забыл его открыть.");
        if !self.app_error.is_empty() {
            ui.label(RichText::new(&self.app_error).color(ERR));
        }

        section(ui, "ОБНОВЛЕНИЯ");
        ui.label(format!("Версия программы: {}", update::VERSION));
        ui.checkbox(&mut c.cfg.app.auto_update, "проверять обновления программы и стилей автоматически");
        hint(ui, "Новые версии и готовые стили берутся с GitHub. Обновление ставится по кнопке за пару секунд — время таймера и настройки сохраняются.");
        ui.add_space(4.0);
        let st = self.upd.lock().unwrap().clone();
        ui.horizontal_wrapped(|ui| {
            let busy = matches!(st, update::Status::Checking | update::Status::Downloading { .. });
            if ui.add_enabled(!busy, egui::Button::new("Проверить обновления")).clicked() {
                update::check(&self.upd, false, ui.ctx().clone());
            }
            if let update::Status::Available { version, .. } = &st {
                if ui.button(RichText::new(format!("⬇  Обновить до {version}")).color(OK).strong()).clicked() {
                    update::install(&self.upd, self.core.clone(), ui.ctx().clone());
                }
            }
            if ui.link("страница релизов").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(update::releases_page()));
            }
        });
        match &st {
            update::Status::Checking => {
                ui.label(RichText::new("Проверяю…").color(MUTED));
            }
            update::Status::UpToDate => {
                ui.label(RichText::new("У тебя последняя версия ✔").color(OK));
            }
            update::Status::Available { notes, .. } if !notes.trim().is_empty() => {
                ui.label(RichText::new("Что нового:").color(MUTED));
                hint(ui, notes);
            }
            update::Status::Downloading { done, total, .. } => {
                let frac = if *total > 0 { *done as f32 / *total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(frac).show_percentage());
            }
            update::Status::Failed(e) => {
                ui.label(RichText::new(format!("Не получилось: {e}")).color(ERR));
            }
            _ => {}
        }

        section(ui, "ПРОГРАММА");
        hint(ui, "Крестик не выключает таймер — он работает в трее. Открыть окно снова: клик по значку в трее или ещё раз запустить DonathonTimer.exe.");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Открыть папку программы").clicked() {
                win::open_folder(&base_dir());
            }
        });
        ui.add_space(6.0);
        if !self.confirm_quit {
            if ui.button(RichText::new("Выключить таймер полностью").color(ERR)).clicked() {
                self.confirm_quit = true;
            }
        } else {
            ui.label(RichText::new("Выключить? Донаты перестанут засчитываться, таймер в OBS остановится. Оставшееся время сохранится.").color(WARN));
            ui.horizontal(|ui| {
                if ui.button("Да, выключить").clicked() {
                    c.save_state();
                    c.save_config();
                    std::process::exit(0);
                }
                if ui.button("Отмена").clicked() {
                    self.confirm_quit = false;
                }
            });
        }
    }
}

/// Примерный вид таймера: цвет, обводка, тень, свечение, подложка.
impl App {
    fn sync_theme(&mut self, ctx: &egui::Context, t: &theme::Theme) {
        if t.bg_image != self.bg_path {
            self.bg_path = t.bg_image.clone();
            self.bg_tex = None;
            if !t.bg_image.is_empty() {
                match load_bg(ctx, &t.bg_image) {
                    Ok(tex) => self.bg_tex = Some(tex),
                    Err(e) => self.bg_err = format!("Картинка не открылась: {e}"),
                }
            }
        }
        let key = (t.clone(), self.bg_tex.is_some());
        if self.applied_theme.as_ref() != Some(&key) {
            theme::apply(ctx, t, key.1);
            self.applied_theme = Some(key);
        }
    }

    fn ui_theme(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        section(ui, "ОФОРМЛЕНИЕ ПРОГРАММЫ");
        ui.horizontal_wrapped(|ui| {
            for (name, p) in theme::PRESETS {
                let (bg, acc, tx) = (theme::hex(p.bg, Color32::BLACK), theme::hex(p.accent, Color32::WHITE), theme::hex(p.text, Color32::WHITE));
                let cur = c.cfg.theme.accent == p.accent && c.cfg.theme.bg == p.bg && c.cfg.theme.text == p.text;
                let b = egui::Button::new(RichText::new(*name).color(tx)).fill(bg).stroke(Stroke::new(if cur { 2.5_f32 } else { 1.5 }, acc)).rounding(8.0);
                if ui.add(b).clicked() {
                    c.cfg.theme.accent = p.accent.into();
                    c.cfg.theme.bg = p.bg.into();
                    c.cfg.theme.text = p.text.into();
                }
            }
        });
        ui.add_space(4.0);
        egui::Grid::new("theme").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Акцент (кнопки)");
            color_edit(ui, &mut c.cfg.theme.accent);
            ui.end_row();
            ui.label("Фон");
            color_edit(ui, &mut c.cfg.theme.bg);
            ui.end_row();
            ui.label("Текст");
            color_edit(ui, &mut c.cfg.theme.text);
            ui.end_row();
            ui.label("Картинка на фоне");
            ui.horizontal(|ui| {
                if ui.button("Выбрать картинку…").clicked() {
                    let picked = self.picked.clone();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        if let Some(p) = win::pick_image() {
                            *picked.lock().unwrap() = Some(p);
                            ctx.request_repaint();
                        }
                    });
                }
                if !c.cfg.theme.bg_image.is_empty() && ui.button("Убрать").clicked() {
                    let _ = std::fs::remove_file(&c.cfg.theme.bg_image);
                    c.cfg.theme.bg_image.clear();
                    self.bg_err.clear();
                }
            });
            ui.end_row();
            if !c.cfg.theme.bg_image.is_empty() {
                ui.label("Затемнение картинки");
                ui.add(egui::Slider::new(&mut c.cfg.theme.bg_dim, 0.0..=95.0).suffix(" %").integer());
                ui.end_row();
            }
        });
        if !self.bg_err.is_empty() {
            ui.label(RichText::new(&self.bg_err).color(ERR));
        }
        ui.horizontal(|ui| {
            hint(ui, "Картинка копируется к программе — исходный файл можно удалять.");
            if ui.small_button("Как было").clicked() {
                let img = std::mem::take(&mut c.cfg.theme.bg_image);
                let _ = std::fs::remove_file(&img);
                c.cfg.theme = theme::Theme::default();
                self.bg_err.clear();
            }
        });
    }

    fn stop_capture(&mut self) {
        if self.capturing.take().is_some() {
            self.hk.suspended.store(false, std::sync::atomic::Ordering::SeqCst);
            self.hk.reload();
        }
    }

    fn ui_hotkeys(&mut self, ui: &mut egui::Ui, c: &mut Core) {
        section(ui, "ГОРЯЧИЕ КЛАВИШИ");
        // ждём нажатия нового сочетания
        if let Some(i) = self.capturing {
            let events = ui.input(|inp| inp.events.clone());
            for e in events {
                let egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } = e else { continue };
                let key = physical_key.unwrap_or(key);
                if key == egui::Key::Escape {
                    self.capture_msg.clear();
                    self.stop_capture();
                    break;
                }
                if hotkeys::vk(key).is_none() {
                    self.capture_msg = "Эту клавишу назначить нельзя — выбери другую".into();
                    continue;
                }
                if !(modifiers.ctrl || modifiers.alt || modifiers.shift) && !hotkeys::ok_without_mods(key) {
                    self.capture_msg = "Добавь Ctrl, Alt или Shift — одна буква будет мешать в игре и чате (без них можно F1–F24, PageUp и т. п.)".into();
                    continue;
                }
                let mut new = c.cfg.hotkeys.list.get(i).cloned().unwrap_or_default();
                new.key = key.name().to_string();
                new.ctrl = modifiers.ctrl;
                new.alt = modifiers.alt;
                new.shift = modifiers.shift;
                let same = |h: &hotkeys::Hotkey| h.key == new.key && h.ctrl == new.ctrl && h.alt == new.alt && h.shift == new.shift;
                if let Some(other) = c.cfg.hotkeys.list.iter().enumerate().find(|(j, h)| *j != i && same(h)) {
                    self.capture_msg = format!("{} уже стоит на «{}»", new.combo_text(), other.1.action_text());
                    continue;
                }
                if let Some(h) = c.cfg.hotkeys.list.get_mut(i) {
                    *h = new;
                }
                self.capture_msg.clear();
                self.stop_capture();
                break;
            }
        }

        ui.checkbox(&mut c.cfg.hotkeys.enabled, "включены — работают в игре и когда окно свёрнуто");
        let status = self.hk.status.lock().unwrap().clone();
        let mut remove = None;
        let mut start_capture = None;
        let mut cancel = false;
        egui::Grid::new("hotkeys").num_columns(4).spacing([8.0, 6.0]).show(ui, |ui| {
            for (i, h) in c.cfg.hotkeys.list.iter_mut().enumerate() {
                let capturing = self.capturing == Some(i);
                let text = if capturing { "нажми сочетание…".to_string() } else { h.combo_text() };
                let col = if capturing { theme::accent_hi() } else if h.key.is_empty() { MUTED } else { theme::text() };
                let r = ui
                    .add(egui::Button::new(RichText::new(text).color(col)).min_size(Vec2::new(150.0, 0.0)))
                    .on_hover_text("Нажми и затем нужное сочетание клавиш. Esc — отмена.");
                if r.clicked() {
                    if capturing {
                        cancel = true;
                    } else {
                        start_capture = Some(i);
                    }
                    r.surrender_focus();
                }
                let act = if h.action == "toggle" { "Пауза / старт" } else { "Время" };
                egui::ComboBox::from_id_salt(("hk_act", i)).selected_text(act).width(120.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut h.action, "toggle".to_string(), "Пауза / старт");
                    ui.selectable_value(&mut h.action, "add".to_string(), "Добавить / убрать время");
                });
                if h.action == "add" {
                    ui.add(egui::DragValue::new(&mut h.minutes).range(-600.0..=600.0).speed(0.5).custom_formatter(|v, _| { let v = (v * 10.0).round() / 10.0; if v.fract() == 0.0 { format!("{v:+.0} мин") } else { format!("{v:+.1} мин") } }).custom_parser(|t| t.trim().trim_end_matches("мин").trim().replace('−', "-").replace(',', ".").parse().ok()))
                        .on_hover_text("Минус — убрать время");
                } else {
                    ui.label("");
                }
                ui.horizontal(|ui| {
                    if ui.small_button("убрать").clicked() {
                        remove = Some(i);
                    }
                    if let Some(err) = status.get(i).filter(|s| !s.is_empty()) {
                        ui.label(RichText::new(err).color(ERR));
                    }
                });
                ui.end_row();
            }
        });
        if cancel {
            self.capture_msg.clear();
            self.stop_capture();
        }
        if let Some(i) = start_capture {
            self.capture_msg.clear();
            self.capturing = Some(i);
            self.hk.suspended.store(true, std::sync::atomic::Ordering::SeqCst);
            self.hk.reload();
        }
        if let Some(i) = remove {
            c.cfg.hotkeys.list.remove(i);
            self.stop_capture();
        }
        if !self.capture_msg.is_empty() {
            ui.label(RichText::new(&self.capture_msg).color(WARN));
        }
        ui.horizontal(|ui| {
            if ui.button("+ Добавить клавишу").clicked() {
                c.cfg.hotkeys.list.push(hotkeys::Hotkey::default());
                self.capture_msg.clear();
                self.capturing = Some(c.cfg.hotkeys.list.len() - 1);
                self.hk.suspended.store(true, std::sync::atomic::Ordering::SeqCst);
                self.hk.reload();
            }
            if ui.button("Как было").on_hover_text("Вернуть стандартные клавиши").clicked() {
                c.cfg.hotkeys.list = hotkeys::Hotkeys::default().list;
                self.stop_capture();
            }
            ui.checkbox(&mut c.cfg.hotkeys.sound, "звук при нажатии");
        });
        hint(ui, "Если клавиша «занята другой программой» — её уже забрал Discord, OBS или игра; назначь другую.");
    }
}

/// Загрузить картинку фона (большие уменьшаются, чтобы не есть память)
fn load_bg(ctx: &egui::Context, path: &str) -> Result<egui::TextureHandle, String> {
    let img = image::open(path).map_err(|e| e.to_string())?;
    let img = if img.width() > 1920 || img.height() > 1920 { img.resize(1920, 1920, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Ok(ctx.load_texture("app_bg", ci, egui::TextureOptions::LINEAR))
}

/// Скопировать выбранную картинку к программе; старые копии удаляются
fn set_bg_image(ctx: &egui::Context, src: &std::path::Path) -> Result<String, String> {
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
    let dest = base_dir().join(format!("app_bg_{}.{ext}", now() as u64));
    std::fs::copy(src, &dest).map_err(|e| format!("Не удалось скопировать картинку: {e}"))?;
    let path = dest.to_string_lossy().to_string();
    if let Err(e) = load_bg(ctx, &path) {
        let _ = std::fs::remove_file(&dest);
        return Err(format!("Это не картинка или формат не поддерживается (нужен png, jpg, webp, gif, bmp): {e}"));
    }
    if let Ok(rd) = std::fs::read_dir(base_dir()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("app_bg_") && e.path() != dest {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(path)
}

/// Картинка на весь фон окна (обрезается по краям, как «заполнить») + затемнение цветом фона
fn paint_bg(ctx: &egui::Context, tex: &egui::TextureHandle, dim: f64) {
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(egui::LayerId::background());
    let ts = tex.size_vec2();
    let (sa, ia) = (screen.width() / screen.height().max(1.0), ts.x / ts.y.max(1.0));
    let uv = if ia > sa {
        let w = sa / ia;
        egui::Rect::from_min_max(egui::pos2((1.0 - w) / 2.0, 0.0), egui::pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = ia / sa;
        egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - h) / 2.0), egui::pos2(1.0, (1.0 + h) / 2.0))
    };
    p.image(tex.id(), screen, uv, Color32::WHITE);
    let bg = theme::bg();
    let a = (dim.clamp(0.0, 100.0) / 100.0 * 255.0) as u8;
    p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), a));
}

fn preview(ui: &mut egui::Ui, ov: &Overlay, text: &str) {
    let has_title = !ov.title.is_empty();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if has_title { 150.0 } else { 120.0 }), egui::Sense::hover());
    let p = ui.painter_at(rect);
    // клетчатый фон «прозрачности»
    let cell = 12.0;
    let (cols, rows) = ((rect.width() / cell).ceil() as i32, (rect.height() / cell).ceil() as i32);
    p.rect_filled(rect, 8.0, Color32::from_rgb(28, 29, 36));
    for y in 0..rows {
        for x in 0..cols {
            if (x + y) % 2 == 0 {
                let r = egui::Rect::from_min_size(rect.min + Vec2::new(x as f32 * cell, y as f32 * cell), Vec2::splat(cell));
                p.rect_filled(r.intersect(rect), 0.0, Color32::from_rgb(40, 42, 51));
            }
        }
    }
    let size = (ov.font_size as f32 * 0.5).clamp(24.0, 64.0);
    let font = FontId::new(size, FontFamily::Name("bold".into()));
    let center = rect.center() + Vec2::new(0.0, if has_title { 15.0 } else { 0.0 });
    let galley = p.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE);
    let w = galley.size().x;
    if ov.bg {
        let a = (ov.bg_opacity.clamp(0.0, 100.0) / 100.0 * 255.0) as u8;
        let [r, g, b] = hex_rgb(&ov.bg_color);
        let plate = egui::Rect::from_center_size(center, Vec2::new(w + size * 0.8, size * 1.35));
        p.rect_filled(plate, (ov.bg_radius as f32 * 0.5).min(plate.height() / 2.0), Color32::from_rgba_unmultiplied(r, g, b, a));
    }
    let draw = |offset: Vec2, col: Color32| {
        p.text(center + offset, Align2::CENTER_CENTER, text, font.clone(), col);
    };
    if ov.glow {
        let [r, g, b] = hex_rgb(&ov.glow_color);
        let gs = (ov.glow_size as f32 * 0.25).max(2.0);
        for k in 0..16 {
            let a = k as f32 / 16.0 * std::f32::consts::TAU;
            draw(Vec2::new(a.cos(), a.sin()) * gs, Color32::from_rgba_unmultiplied(r, g, b, 40));
        }
    }
    if ov.shadow {
        let [r, g, b] = hex_rgb(&ov.shadow_color);
        let blur = (ov.shadow_blur as f32 * 0.15).max(0.5);
        for k in 0..8 {
            let a = k as f32 / 8.0 * std::f32::consts::TAU;
            draw(Vec2::new(a.cos() * blur, ov.shadow_y as f32 * 0.5 + a.sin() * blur), Color32::from_rgba_unmultiplied(r, g, b, 90));
        }
    }
    if ov.outline_width > 0.0 {
        let ow = (ov.outline_width as f32 * 0.5).max(1.0);
        let oc = color(&ov.outline_color);
        for k in 0..16 {
            let a = k as f32 / 16.0 * std::f32::consts::TAU;
            draw(Vec2::new(a.cos(), a.sin()) * ow, oc);
        }
    }
    draw(Vec2::ZERO, color(&ov.color));
    if ov.gradient {
        // нижняя половина вторым цветом — намёк на градиент
        let clip = egui::Rect::from_min_max(egui::pos2(rect.min.x, center.y), rect.max);
        ui.painter_at(clip).text(center, Align2::CENTER_CENTER, text, font.clone(), color(&ov.color2).gamma_multiply(0.85));
    }
    if !ov.title.is_empty() {
        let title = if ov.title_upper { ov.title.to_uppercase() } else { ov.title.clone() };
        let (ts, col, col2, grad, ow, oc) = if ov.title_custom {
            ((ov.title_size as f32 / 100.0).clamp(0.1, 1.0), &ov.title_color, &ov.title_color2, ov.title_gradient, ov.title_outline_width, &ov.title_outline_color)
        } else {
            (0.3, &ov.color, &ov.color2, ov.gradient, ov.outline_width / 2.0, &ov.outline_color)
        };
        let tfont = FontId::new((size * ts).max(9.0), FontFamily::Name("bold".into()));
        let gap = if ov.title_custom { ov.title_gap as f32 * 0.3 } else { 0.0 };
        let tpos = center - Vec2::new(0.0, size * 0.55 + tfont.size * 0.6 + gap);
        let tdraw = |offset: Vec2, c: Color32| {
            p.text(tpos + offset, Align2::CENTER_CENTER, &title, tfont.clone(), c);
        };
        if ov.title_custom && ov.title_glow {
            let [r, g, b] = hex_rgb(&ov.title_glow_color);
            let gs = (ov.title_glow_size as f32 * 0.2).max(1.5);
            for k in 0..12 {
                let a = k as f32 / 12.0 * std::f32::consts::TAU;
                tdraw(Vec2::new(a.cos(), a.sin()) * gs, Color32::from_rgba_unmultiplied(r, g, b, 45));
            }
        }
        if ow > 0.0 {
            let w = (ow as f32 * 0.5).max(0.8);
            for k in 0..12 {
                let a = k as f32 / 12.0 * std::f32::consts::TAU;
                tdraw(Vec2::new(a.cos(), a.sin()) * w, color(oc));
            }
        }
        tdraw(Vec2::ZERO, color(col));
        if grad {
            let clip = egui::Rect::from_min_max(egui::pos2(rect.min.x, tpos.y), egui::pos2(rect.max.x, tpos.y + tfont.size));
            ui.painter_at(clip).text(tpos, Align2::CENTER_CENTER, &title, tfont.clone(), color(col2).gamma_multiply(0.85));
        }
    }
    p.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, Color32::from_rgb(45, 48, 59)));
}

fn main() -> eframe::Result<()> {
    let port = port();
    let args: Vec<String> = std::env::args().collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    // для установщика: аккуратно выключить запущенную копию (с сохранением времени)
    if has("--quit") {
        let _ = ureq::post(&format!("http://127.0.0.1:{port}/api/quit"))
            .set("X-Donathon", "1")
            .timeout(Duration::from_secs(3))
            .call();
        return Ok(());
    }
    let start_hidden = has("--tray");
    update::cleanup();
    let core: Shared = Arc::new(Mutex::new(Core::load()));

    // после обновления старая копия ещё секунду держит порт — подождём
    let mut bound = net::start_server(core.clone(), port);
    if has("--after-update") {
        for _ in 0..40 {
            if bound.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
            bound = net::start_server(core.clone(), port);
        }
    }
    if bound.is_err() {
        // уже запущен — просим ту копию показать окно и выходим
        let ok = ureq::post(&format!("http://127.0.0.1:{port}/api/show")).timeout(Duration::from_secs(2)).call().is_ok();
        if !ok {
            win::message(&format!(
                "Порт {port} занят. Скорее всего, открыта старая версия таймера (окно консоли start.bat) — закрой её и запусти снова."
            ));
        }
        return Ok(());
    }
    net::start_pollers(core.clone());
    twitch::start(core.clone());
    core::log("Donathon Timer запущен");

    let (show_tb, icon) = {
        let mut c = core.lock().unwrap();
        c.cfg.app.autostart = win::autostart_enabled();
        (c.cfg.app.show_in_taskbar, load_icon())
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([560.0, 860.0])
            .with_min_inner_size([420.0, 480.0])
            .with_icon(Arc::new(egui::IconData { rgba: icon.0, width: icon.1, height: icon.2 }))
            .with_visible(!start_hidden),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            win::set_taskbar_pref(show_tb);
            win::set_taskbar(TITLE, show_tb);
            Ok(Box::new(App::new(cc, core, port, start_hidden)))
        }),
    )
}
