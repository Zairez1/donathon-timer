//! Настройки, состояние таймера и правила начисления времени.
//! Файлы config.json / state.json лежат рядом с exe и совместимы с прошлой версией.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Shared = Arc<Mutex<Core>>;

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn log(msg: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(base_dir().join("donathon.log")) {
        let _ = writeln!(f, "[{:.0}] {}", now(), msg);
    }
}

// ------------------------------------------------------------------ настройки

#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Service {
    pub enabled: bool,
    pub token: String,
    /// DonationAlerts: своё приложение (ID + API-ключ) и токен обновления
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_secret: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refresh_token: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub expires_at: f64,
    /// Monobank: название банки (пусто = первая банка)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(default)]
pub struct Rate {
    pub amount: f64,
    pub seconds: f64,
}
impl Default for Rate {
    fn default() -> Self {
        Rate { amount: 100.0, seconds: 60.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct AppOpts {
    pub show_in_taskbar: bool,
    pub autostart: bool,
    pub auto_update: bool,
}
impl Default for AppOpts {
    fn default() -> Self {
        AppOpts { show_in_taskbar: true, autostart: false, auto_update: true }
    }
}

/// Вид таймера в OBS. Имена полей совпадают с тем, что читает overlay.html.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Overlay {
    pub font_family: String,
    pub font_weight: f64,
    pub font_size: f64,
    pub letter_spacing: f64,
    pub italic: bool,
    pub format: String,
    pub color: String,
    pub gradient: bool,
    pub color2: String,
    pub accent: String,
    pub outline_width: f64,
    pub outline_color: String,
    pub shadow: bool,
    pub shadow_color: String,
    pub shadow_blur: f64,
    pub shadow_y: f64,
    pub glow: bool,
    pub glow_color: String,
    pub glow_size: f64,
    pub bg: bool,
    pub bg_color: String,
    pub bg_opacity: f64,
    pub bg_radius: f64,
    pub show_popups: bool,
    pub title: String,
    pub end_text: String,
    /// свой вид заголовка; выключено — заголовок выглядит как таймер
    pub title_custom: bool,
    /// пусто = шрифт таймера
    pub title_font: String,
    pub title_weight: f64,
    /// размер в % от размера таймера
    pub title_size: f64,
    pub title_letter_spacing: f64,
    pub title_italic: bool,
    pub title_upper: bool,
    pub title_color: String,
    pub title_gradient: bool,
    pub title_color2: String,
    pub title_outline_width: f64,
    pub title_outline_color: String,
    pub title_glow: bool,
    pub title_glow_color: String,
    pub title_glow_size: f64,
    /// отступ до таймера, px
    pub title_gap: f64,
}
impl Default for Overlay {
    fn default() -> Self {
        Overlay {
            font_family: "Rubik".into(),
            font_weight: 800.0,
            font_size: 110.0,
            letter_spacing: 2.0,
            italic: false,
            format: "hms".into(),
            color: "#ffffff".into(),
            gradient: false,
            color2: "#ffb3c1".into(),
            accent: "#ff4d6d".into(),
            outline_width: 3.0,
            outline_color: "#000000".into(),
            shadow: true,
            shadow_color: "#000000".into(),
            shadow_blur: 10.0,
            shadow_y: 4.0,
            glow: false,
            glow_color: "#ff4d6d".into(),
            glow_size: 18.0,
            bg: false,
            bg_color: "#000000".into(),
            bg_opacity: 50.0,
            bg_radius: 18.0,
            show_popups: true,
            title: String::new(),
            end_text: "СТРИМ ОКОНЧЕН".into(),
            title_custom: false,
            title_font: String::new(),
            title_weight: 800.0,
            title_size: 28.0,
            title_letter_spacing: 4.0,
            title_italic: false,
            title_upper: false,
            title_color: "#ffd166".into(),
            title_gradient: false,
            title_color2: "#ff8fab".into(),
            title_outline_width: 2.0,
            title_outline_color: "#000000".into(),
            title_glow: false,
            title_glow_color: "#ffd166".into(),
            title_glow_size: 12.0,
            title_gap: 6.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Config {
    pub donatepay: Service,
    pub donatello: Service,
    pub donationalerts: Service,
    pub streamelements: Service,
    pub monobank: Service,
    /// За каждые `amount` единиц валюты — `seconds` секунд (пропорционально)
    pub rates: BTreeMap<String, Rate>,
    pub multiplier: f64,
    pub max_hours: f64,
    pub app: AppOpts,
    pub overlay: Overlay,
    /// свои стили — хранятся только у этого пользователя
    pub my_styles: Vec<crate::presets::Preset>,
    pub twitch: Twitch,
    pub stats: crate::stats::StatsCfg,
    pub hotkeys: crate::hotkeys::Hotkeys,
    /// оформление самой программы
    pub theme: crate::theme::Theme,
}

// ------------------------------------------------------------------ Twitch

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(default)]
pub struct TwRule {
    pub on: bool,
    pub seconds: f64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Twitch {
    pub enabled: bool,
    /// логин канала (как в ссылке twitch.tv/логин)
    pub channel: String,
    /// своё приложение Twitch и вход (нужно для фолловеров и баллов)
    pub client_id: String,
    pub token: String,
    pub token_login: String,
    pub token_expires: f64,
    pub sub_paid: TwRule,
    pub follow: TwRule,
    pub sub_gift: TwRule,
    pub gift_upgrade: TwRule,
    pub sub_prime: TwRule,
    /// рейд: секунд за зрителя
    pub raid: TwRule,
    pub raid_min: f64,
    /// биты: `seconds` за каждые `bits_per`
    pub bits: TwRule,
    pub bits_per: f64,
    /// баллы канала: `seconds` за активацию награды (пусто = любая награда)
    pub points: TwRule,
    pub points_reward: String,
}
impl Default for Twitch {
    fn default() -> Self {
        let r = |s| TwRule { on: false, seconds: s };
        Twitch {
            enabled: false,
            channel: String::new(),
            client_id: String::new(),
            token: String::new(),
            token_login: String::new(),
            token_expires: 0.0,
            sub_paid: r(300.0),
            follow: r(10.0),
            sub_gift: r(300.0),
            gift_upgrade: r(120.0),
            sub_prime: r(300.0),
            raid: r(5.0),
            raid_min: 5.0,
            bits: r(60.0),
            bits_per: 100.0,
            points: r(30.0),
            points_reward: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TwEvent {
    PaidSub { tier: String, months: u32 },
    Prime { months: u32 },
    Gift { to: String },
    GiftUpgrade,
    Follow,
    Raid { viewers: u64 },
    Bits { bits: u64 },
    Points { reward: String, cost: u64 },
}
impl Default for Config {
    fn default() -> Self {
        let mut rates = BTreeMap::new();
        rates.insert("RUB".into(), Rate { amount: 100.0, seconds: 60.0 });
        rates.insert("UAH".into(), Rate { amount: 50.0, seconds: 60.0 });
        rates.insert("USD".into(), Rate { amount: 1.0, seconds: 60.0 });
        rates.insert("EUR".into(), Rate { amount: 1.0, seconds: 60.0 });
        Config {
            donatepay: Service::default(),
            donatello: Service::default(),
            donationalerts: Service::default(),
            streamelements: Service::default(),
            monobank: Service::default(),
            rates,
            multiplier: 1.0,
            max_hours: 0.0,
            app: AppOpts::default(),
            overlay: Overlay::default(),
            my_styles: vec![],
            twitch: Twitch::default(),
            stats: Default::default(),
            hotkeys: Default::default(),
            theme: Default::default(),
        }
    }
}

impl Config {
    pub fn svc(&self, i: usize) -> &Service {
        match i {
            0 => &self.donatepay,
            1 => &self.donatello,
            2 => &self.donationalerts,
            3 => &self.streamelements,
            _ => &self.monobank,
        }
    }
    pub fn svc_mut(&mut self, i: usize) -> &mut Service {
        match i {
            0 => &mut self.donatepay,
            1 => &mut self.donatello,
            2 => &mut self.donationalerts,
            3 => &mut self.streamelements,
            _ => &mut self.monobank,
        }
    }
}

// ------------------------------------------------------------------ состояние

/// Какие донаты сервиса уже засчитаны (для новых сервисов)
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Seen {
    pub token_hash: String,
    pub init: bool,
    pub ids: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Event {
    pub id: u64,
    pub seconds: i64,
    pub ts: f64,
    pub source: String,
    pub name: String,
    pub amount: f64,
    pub currency: String,
    pub message: String,
    /// подпись вместо суммы (для событий Twitch: «подписка», «рейд 25 зрителей»…)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct State {
    pub running: bool,
    pub end_at: f64,
    pub remaining: f64,
    pub total_added: f64,
    pub event_seq: u64,
    pub events: Vec<Event>,
    pub log: Vec<Event>,
    pub dp_last_id: Option<i64>,
    pub dp_token_hash: String,
    pub dl_seen: Vec<String>,
    pub dl_init: bool,
    pub dl_token_hash: String,
    pub seen: BTreeMap<String, Seen>,
    pub stats: crate::stats::Stats,
}
impl Default for State {
    fn default() -> Self {
        State {
            running: false,
            end_at: 0.0,
            remaining: 3600.0,
            total_added: 0.0,
            event_seq: 0,
            events: vec![],
            log: vec![],
            dp_last_id: None,
            dp_token_hash: String::new(),
            dl_seen: vec![],
            dl_init: false,
            dl_token_hash: String::new(),
            seen: BTreeMap::new(),
            stats: Default::default(),
        }
    }
}

#[derive(Clone, Default)]
pub struct SvcStatus {
    pub ok: Option<bool>,
    pub last: f64,
    pub error: String,
    pub count: u32,
    /// что показать рядом со статусом (например, название банки)
    pub detail: String,
}

pub const SVC_COUNT: usize = crate::services::COUNT;

pub struct Core {
    pub cfg: Config,
    pub st: State,
    /// по индексам services::SERVICES
    pub status: [SvcStatus; SVC_COUNT],
    /// просьба к опросчику проверить сервис сразу (после смены ключа)
    pub poke: [bool; SVC_COUNT],
    /// защита входа через DonationAlerts (параметр state)
    pub da_state: String,
    /// Twitch: 0 = чат (сабки, рейды, биты), 1 = EventSub (фолловеры, баллы)
    pub tw_status: [SvcStatus; 2],
    pub tw_poke: bool,
    pub tw_state: String,
    /// состояние обновления курсов (для окна)
    pub rates_msg: String,
}

fn read_json<T: DeserializeOwned + Default>(name: &str) -> T {
    let path = base_dir().join(name);
    match fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|e| {
            log(&format!("не удалось прочитать {name}: {e}, беру значения по умолчанию"));
            T::default()
        }),
        Err(_) => T::default(),
    }
}

fn write_json<T: Serialize>(name: &str, v: &T) {
    let path = base_dir().join(name);
    let tmp = path.with_extension("json.tmp");
    if let Ok(s) = serde_json::to_string_pretty(v) {
        if fs::write(&tmp, s).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

impl Core {
    pub fn load() -> Self {
        let mut c = Core::new(read_json("config.json"), read_json("state.json"));
        // первый запуск со статистикой: собираем её из того, что есть в списке донатов
        if c.st.stats.since == 0.0 {
            let mut s = crate::stats::Stats::default();
            for e in c.st.log.iter().rev() {
                if e.source != crate::stats::TEST_SOURCE && e.label.is_empty() && e.amount > 0.0 {
                    s.add_donation(&e.source, &e.name, e.amount, &e.currency, e.seconds as f64, e.ts);
                }
            }
            if s.since == 0.0 {
                s.since = now();
            }
            c.st.stats = s;
        }
        c
    }

    pub fn new(cfg: Config, st: State) -> Self {
        Core {
            cfg,
            st,
            status: Default::default(),
            poke: [false; SVC_COUNT],
            da_state: String::new(),
            tw_status: Default::default(),
            tw_poke: false,
            tw_state: String::new(),
            rates_msg: String::new(),
        }
    }

    /// Сколько секунд даёт событие Twitch и как его подписать. None — правило выключено.
    pub fn twitch_seconds(&self, ev: &TwEvent, force: bool) -> Option<(f64, String)> {
        let t = &self.cfg.twitch;
        let pick = |r: &TwRule| (r.on || force).then_some(r.seconds.max(0.0));
        let months = |m: u32| if m > 1 { format!(", {m} мес.") } else { String::new() };
        let (secs, label) = match ev {
            TwEvent::PaidSub { tier, months: m } => {
                let lvl = match tier.as_str() {
                    "2000" => " Tier 2",
                    "3000" => " Tier 3",
                    _ => "",
                };
                (pick(&t.sub_paid)?, format!("подписка{lvl}{}", months(*m)))
            }
            TwEvent::Prime { months: m } => (pick(&t.sub_prime)?, format!("Prime-подписка{}", months(*m))),
            TwEvent::Gift { to } => (
                pick(&t.sub_gift)?,
                if to.is_empty() { "подарил подписку".to_string() } else { format!("подарил подписку → {to}") },
            ),
            TwEvent::GiftUpgrade => (pick(&t.gift_upgrade)?, "продлил подарочную подписку".to_string()),
            TwEvent::Follow => (pick(&t.follow)?, "фоллоу".to_string()),
            TwEvent::Raid { viewers } => {
                let s = pick(&t.raid)?;
                if (*viewers as f64) < t.raid_min && !force {
                    return None;
                }
                (s * *viewers as f64, format!("рейд, {viewers} зрит."))
            }
            TwEvent::Bits { bits } => {
                let s = pick(&t.bits)?;
                let per = if t.bits_per > 0.0 { t.bits_per } else { 100.0 };
                (s * *bits as f64 / per, format!("{bits} битов"))
            }
            TwEvent::Points { reward, cost } => {
                let s = pick(&t.points)?;
                let want = t.points_reward.trim().to_lowercase();
                if !force && !want.is_empty() && reward.trim().to_lowercase() != want {
                    return None;
                }
                (s, format!("баллы: {reward} ({cost})"))
            }
        };
        let mult = if self.cfg.multiplier > 0.0 { self.cfg.multiplier } else { 1.0 };
        Some((secs * mult, label))
    }

    /// Событие Twitch → время в таймер. `force` — для кнопки «проверить» (даже если правило выключено).
    pub fn handle_twitch(&mut self, ev: &TwEvent, name: &str, force: bool) -> bool {
        let Some((secs, label)) = self.twitch_seconds(ev, force) else { return false };
        let name = if name.trim().is_empty() { "Аноним" } else { name.trim() };
        let added = self.add_time(
            secs,
            Some(Event { source: "Twitch".into(), name: name.into(), label: label.clone(), ..Default::default() }),
        );
        log(&format!("[Twitch] {name}: {label} -> +{added:.0} сек"));
        if !force {
            let (kind, extra) = match ev {
                TwEvent::PaidSub { .. } => ("sub", None),
                TwEvent::Prime { .. } => ("prime", None),
                TwEvent::Gift { .. } => ("gift", None),
                TwEvent::GiftUpgrade => ("upgrade", None),
                TwEvent::Follow => ("follow", None),
                TwEvent::Raid { viewers } => ("raid", Some(("raid_viewers", *viewers))),
                TwEvent::Bits { bits } => ("cheers", Some(("bits", *bits))),
                TwEvent::Points { .. } => ("points", None),
            };
            self.st.stats.add_twitch(kind, extra, added, now());
            self.save_state();
        }
        true
    }

    /// Засчитать новые донаты сервиса. `items` — (id, имя, сумма, валюта, сообщение), сначала новые.
    /// При первом опросе с этим ключом всё, что уже есть, только запоминается.
    pub fn take_new(&mut self, source: &str, key: &str, token_hash: &str, items: &[(String, String, f64, String, String)]) -> usize {
        let seen = self.st.seen.entry(key.to_string()).or_default();
        if seen.token_hash != token_hash {
            *seen = Seen { token_hash: token_hash.to_string(), ..Default::default() };
        }
        if !seen.init {
            seen.ids = items.iter().map(|it| it.0.clone()).take(300).collect();
            seen.init = true;
            self.save_state();
            return 0;
        }
        let new: Vec<_> = items.iter().filter(|it| !seen.ids.contains(&it.0)).cloned().collect();
        for (id, name, amount, cur, msg) in new.iter().rev() {
            self.handle_donation(source, name, *amount, cur, msg);
            let seen = self.st.seen.get_mut(key).unwrap();
            seen.ids.insert(0, id.clone());
        }
        if let Some(s) = self.st.seen.get_mut(key) {
            s.ids.truncate(300);
        }
        self.save_state();
        new.len()
    }

    pub fn save_config(&self) {
        write_json("config.json", &self.cfg);
    }

    pub fn save_state(&self) {
        write_json("state.json", &self.st);
    }

    pub fn remaining(&self) -> f64 {
        if self.st.running {
            (self.st.end_at - now()).max(0.0)
        } else {
            self.st.remaining.max(0.0)
        }
    }

    pub fn set_remaining(&mut self, secs: f64) {
        let s = secs.max(0.0);
        if self.st.running {
            self.st.end_at = now() + s;
        } else {
            self.st.remaining = s;
        }
    }

    pub fn start(&mut self) {
        if !self.st.running {
            self.st.end_at = now() + self.st.remaining.max(0.0);
            self.st.running = true;
            self.save_state();
        }
    }

    pub fn pause(&mut self) {
        if self.st.running {
            self.st.remaining = self.remaining();
            self.st.running = false;
            self.save_state();
        }
    }

    pub fn reset(&mut self, secs: f64) {
        self.st.running = false;
        self.st.remaining = secs.max(0.0);
        self.st.total_added = 0.0;
        self.st.log.clear();
        self.reset_stats();
    }

    /// Добавить (или отнять) время. Возвращает фактически добавленные секунды (с учётом потолка).
    pub fn add_time(&mut self, secs: f64, ev: Option<Event>) -> f64 {
        let cur = self.remaining();
        let mut secs = secs;
        let cap = self.cfg.max_hours * 3600.0;
        if cap > 0.0 && secs > 0.0 {
            secs = secs.min(cap - cur).max(0.0);
        }
        self.set_remaining(cur + secs);
        if secs > 0.0 {
            self.st.total_added += secs.round();
        }
        if let Some(mut e) = ev {
            self.st.event_seq += 1;
            e.id = self.st.event_seq;
            e.seconds = secs.round() as i64;
            e.ts = now();
            self.st.events.push(e.clone());
            let n = self.st.events.len();
            if n > 30 {
                self.st.events.drain(..n - 30);
            }
            self.st.log.insert(0, e);
            self.st.log.truncate(100);
        }
        self.save_state();
        secs
    }

    pub fn seconds_for(&self, amount: f64, currency: &str) -> Option<f64> {
        let r = self.cfg.rates.get(&currency.to_uppercase())?;
        if r.amount <= 0.0 {
            return None;
        }
        let mult = if self.cfg.multiplier > 0.0 { self.cfg.multiplier } else { 1.0 };
        Some(amount / r.amount * r.seconds * mult)
    }

    pub fn handle_donation(&mut self, source: &str, name: &str, amount: f64, currency: &str, message: &str) {
        let currency = currency.to_uppercase();
        let secs = match self.seconds_for(amount, &currency) {
            Some(s) => s,
            None => {
                log(&format!("[{source}] {name}: {amount} {currency} — нет правила для этой валюты, время не добавлено"));
                0.0
            }
        };
        let name = if name.trim().is_empty() { "Аноним" } else { name.trim() };
        let added = self.add_time(
            secs,
            Some(Event {
                source: source.into(),
                name: name.into(),
                amount,
                currency: currency.clone(),
                message: message.chars().take(200).collect(),
                ..Default::default()
            }),
        );
        log(&format!("[{source}] {name}: {amount} {currency} -> +{:.0} сек", added));
        if source != crate::stats::TEST_SOURCE {
            self.st.stats.add_donation(source, name, amount, &currency, added, now());
            self.save_state();
        }
    }

    /// Статистика с нуля (новый донатон)
    pub fn reset_stats(&mut self) {
        self.st.stats = crate::stats::Stats { since: now(), ..Default::default() };
        self.save_state();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> Core {
        Core::new(Config::default(), State::default())
    }

    #[test]
    fn stats_skip_tests_and_count_real() {
        let mut c = core();
        c.handle_donation("Тест", "a", 500.0, "RUB", "");
        c.handle_donation("DonatePay", "b", 300.0, "RUB", "");
        c.cfg.twitch.sub_paid = TwRule { on: true, seconds: 60.0 };
        c.handle_twitch(&TwEvent::PaidSub { tier: "1000".into(), months: 1 }, "x", true); // «проверить»
        c.handle_twitch(&TwEvent::PaidSub { tier: "1000".into(), months: 1 }, "y", false);
        let s = &c.st.stats;
        assert_eq!(s.money.len(), 1);
        assert_eq!(s.money["DonatePay|RUB"].sum, 300.0);
        assert_eq!(s.twitch["sub"], 1);
        c.reset(3600.0);
        assert!(c.st.stats.money.is_empty());
    }

    #[test]
    fn twitch_rules() {
        let mut c = core();
        c.st.remaining = 0.0;
        // выключено — ничего не добавляет
        assert!(!c.handle_twitch(&TwEvent::PaidSub { tier: "1000".into(), months: 1 }, "a", false));
        c.cfg.twitch.sub_paid = TwRule { on: true, seconds: 300.0 };
        assert!(c.handle_twitch(&TwEvent::PaidSub { tier: "1000".into(), months: 1 }, "a", false));
        assert_eq!(c.remaining().round(), 300.0);
        assert_eq!(c.st.log[0].source, "Twitch");
        // рейд: секунды за зрителя и минимум
        c.cfg.twitch.raid = TwRule { on: true, seconds: 5.0 };
        c.cfg.twitch.raid_min = 10.0;
        assert!(c.twitch_seconds(&TwEvent::Raid { viewers: 3 }, false).is_none());
        assert_eq!(c.twitch_seconds(&TwEvent::Raid { viewers: 20 }, false).unwrap().0, 100.0);
        // биты пропорционально
        c.cfg.twitch.bits = TwRule { on: true, seconds: 60.0 };
        c.cfg.twitch.bits_per = 100.0;
        assert_eq!(c.twitch_seconds(&TwEvent::Bits { bits: 250 }, false).unwrap().0, 150.0);
        // баллы: только нужная награда
        c.cfg.twitch.points = TwRule { on: true, seconds: 30.0 };
        c.cfg.twitch.points_reward = "Продлить стрим".into();
        assert!(c.twitch_seconds(&TwEvent::Points { reward: "Другое".into(), cost: 100 }, false).is_none());
        assert!(c.twitch_seconds(&TwEvent::Points { reward: "продлить стрим".into(), cost: 100 }, false).is_some());
        // кнопка «проверить» работает даже при выключенном правиле
        assert!(c.twitch_seconds(&TwEvent::Follow, true).is_some());
        // множитель
        c.cfg.multiplier = 2.0;
        assert_eq!(c.twitch_seconds(&TwEvent::PaidSub { tier: "1000".into(), months: 1 }, false).unwrap().0, 600.0);
    }

    #[test]
    fn new_services_count_only_new_donations() {
        let mut c = core();
        c.st.remaining = 0.0;
        let it = |id: &str, amt: f64| (id.to_string(), "Петя".to_string(), amt, "RUB".to_string(), String::new());
        // первый опрос: старые донаты не считаются
        assert_eq!(c.take_new("DonationAlerts", "donationalerts", "h1", &[it("2", 100.0), it("1", 100.0)]), 0);
        assert_eq!(c.remaining(), 0.0);
        // пришёл новый
        assert_eq!(c.take_new("DonationAlerts", "donationalerts", "h1", &[it("3", 200.0), it("2", 100.0)]), 1);
        assert_eq!(c.remaining().round(), 120.0);
        assert_eq!(c.st.log[0].source, "DonationAlerts");
        // повтор не считается
        assert_eq!(c.take_new("DonationAlerts", "donationalerts", "h1", &[it("3", 200.0)]), 0);
        // сменили ключ — снова только запоминаем
        assert_eq!(c.take_new("DonationAlerts", "donationalerts", "h2", &[it("9", 999.0)]), 0);
        assert_eq!(c.remaining().round(), 120.0);
    }

    #[test]
    fn rates_are_proportional() {
        let c = core();
        assert_eq!(c.seconds_for(250.0, "RUB"), Some(150.0)); // 100 ₽ = 60 сек
        assert_eq!(c.seconds_for(50.0, "uah"), Some(60.0));
        assert_eq!(c.seconds_for(10.0, "KZT"), None);
    }

    #[test]
    fn donation_adds_time_and_logs() {
        let mut c = core();
        c.st.remaining = 100.0;
        c.handle_donation("Test", "Вася", 200.0, "RUB", "го");
        assert_eq!(c.remaining().round(), 220.0);
        assert_eq!(c.st.log[0].seconds, 120);
        assert_eq!(c.st.events.last().unwrap().name, "Вася");
    }

    #[test]
    fn multiplier_and_cap() {
        let mut c = core();
        c.cfg.multiplier = 2.0;
        assert_eq!(c.seconds_for(100.0, "RUB"), Some(120.0));
        c.st.remaining = 100.0;
        c.cfg.max_hours = 0.1; // 360 сек
        c.add_time(10_000.0, None);
        assert_eq!(c.remaining().round(), 360.0);
        c.add_time(-60.0, None);
        assert_eq!(c.remaining().round(), 300.0);
    }

    #[test]
    fn reads_old_python_files() {
        let cfg: Config = serde_json::from_str(r#"{"donatepay":{"enabled":true,"token":"x","interval":20},"multiplier":1,"overlay":{"font_weight":800,"outline":true}}"#).unwrap();
        assert!(cfg.donatepay.enabled);
        assert_eq!(cfg.overlay.font_weight, 800.0);
        assert_eq!(cfg.rates["RUB"].amount, 100.0);
        let st: State = serde_json::from_str(r#"{"remaining": 5025.5, "total_added": 60, "dp_last_id": null, "log":[{"id":1,"seconds":60,"ts":1.5,"source":"Тест","name":"a","amount":100.0,"currency":"RUB","message":""}]}"#).unwrap();
        assert_eq!(st.remaining, 5025.5);
        assert_eq!(st.log.len(), 1);
    }
}
