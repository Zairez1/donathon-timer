//! Готовые стили таймера. Список лежит в репозитории (assets/presets.json) и подтягивается
//! с GitHub без обновления программы; последний скачанный список хранится рядом с exe.
//! Свои стили пользователя живут только в его config.json.

use crate::core::{base_dir, log, Overlay};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BUILTIN: &str = include_str!("../assets/presets.json");
const CACHE: &str = "presets.json";
/// поля с текстами — не часть стиля, стиль их не трогает
const NOT_STYLE: &[&str] = &["title", "end_text", "show_popups"];

#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub style: Map<String, Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct File {
    presets: Vec<Preset>,
}

pub type Store = Arc<Mutex<Vec<Preset>>>;

fn parse(s: &str) -> Option<Vec<Preset>> {
    let f: File = serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()?;
    let v: Vec<Preset> = f.presets.into_iter().filter(|p| !p.name.trim().is_empty() && !p.style.is_empty()).collect();
    (!v.is_empty()).then_some(v)
}

/// Скачанный ранее список, а если его нет — встроенный
pub fn load() -> Store {
    let list = std::fs::read_to_string(base_dir().join(CACHE)).ok().and_then(|s| parse(&s)).unwrap_or_else(|| parse(BUILTIN).unwrap_or_default());
    Arc::new(Mutex::new(list))
}

fn url() -> String {
    std::env::var("DONATHON_PRESETS_URL")
        .unwrap_or_else(|_| format!("https://raw.githubusercontent.com/{}/main/assets/presets.json", crate::update::REPO))
}

/// Обновить список с GitHub в фоне
pub fn fetch(store: &Store, ctx: eframe::egui::Context) {
    let store = store.clone();
    std::thread::spawn(move || {
        let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(15));
        if let Ok(tls) = native_tls::TlsConnector::new() {
            b = b.tls_connector(Arc::new(tls));
        }
        let text = match b.build().get(&url()).call().map(|r| r.into_string()) {
            Ok(Ok(t)) => t,
            _ => return, // нет сети — остаёмся со старым списком
        };
        let Some(list) = parse(&text) else {
            log("Стили с GitHub: файл не прочитался, оставляю прежние");
            return;
        };
        let mut cur = store.lock().unwrap();
        if *cur != list {
            let tmp = base_dir().join("presets.json.tmp");
            if std::fs::write(&tmp, &text).is_ok() {
                let _ = std::fs::rename(&tmp, base_dir().join(CACHE));
            }
            log(&format!("Стили обновлены с GitHub: {} шт.", list.len()));
            *cur = list;
            ctx.request_repaint();
        }
    });
}

/// Наложить стиль на текущие настройки (поля, которых нет в стиле, не меняются)
pub fn apply(ov: &mut Overlay, style: &Map<String, Value>) {
    let Ok(Value::Object(mut cur)) = serde_json::to_value(&*ov) else { return };
    for (k, v) in style {
        if cur.contains_key(k) && !NOT_STYLE.contains(&k.as_str()) {
            cur.insert(k.clone(), v.clone());
        }
    }
    if let Ok(new) = serde_json::from_value::<Overlay>(Value::Object(cur)) {
        *ov = new;
    }
}

/// Текущий вид как стиль (без текстов)
pub fn capture(ov: &Overlay) -> Map<String, Value> {
    match serde_json::to_value(ov) {
        Ok(Value::Object(mut m)) => {
            for k in NOT_STYLE {
                m.remove(*k);
            }
            m
        }
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_list_is_valid() {
        let list = parse(BUILTIN).expect("assets/presets.json должен читаться");
        assert!(list.len() >= 6);
        // каждое поле стиля должно существовать в Overlay, иначе стиль молча не применится
        let fields = capture(&Overlay::default());
        for p in &list {
            for k in p.style.keys() {
                assert!(fields.contains_key(k), "в стиле «{}» неизвестное поле {k}", p.name);
            }
        }
    }

    #[test]
    fn apply_keeps_texts_and_roundtrips() {
        let mut ov = Overlay::default();
        ov.title = "ДОНАТОН".into();
        let neon = parse(BUILTIN).unwrap().into_iter().find(|p| p.name == "Неон").unwrap();
        apply(&mut ov, &neon.style);
        assert_eq!(ov.font_family, "Tektur");
        assert!(ov.glow);
        assert_eq!(ov.title, "ДОНАТОН");
        // свой стиль: сохранить и вернуть
        let mine = capture(&ov);
        let mut other = Overlay::default();
        apply(&mut other, &mine);
        assert_eq!(other.font_family, "Tektur");
        assert_eq!(other.title, "");
    }
}
