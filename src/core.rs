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
        Core::new(read_json("config.json"), read_json("state.json"))
    }

    pub fn new(cfg: Config, st: State) -> Self {
        Core { cfg, st, status: Default::default(), poke: [false; SVC_COUNT], da_state: String::new() }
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
        self.save_state();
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> Core {
        Core::new(Config::default(), State::default())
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
