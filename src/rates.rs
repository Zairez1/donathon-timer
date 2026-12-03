//! Курсы валют к рублю для статистики: раз в неделю берутся из интернета.
//! Сначала курс ЦБ РФ (cbr-xml-daily.ru), если недоступен — open.er-api.com.

use crate::core::{log, now, Shared};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const WEEK: f64 = 7.0 * 24.0 * 3600.0;
static BUSY: AtomicBool = AtomicBool::new(false);

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(15));
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

/// Курсы ЦБ: валюта → рублей за 1 единицу; плюс дата курса
pub fn parse_cbr(v: &Value) -> Option<(BTreeMap<String, f64>, String)> {
    let mut out = BTreeMap::new();
    for (code, x) in v.get("Valute")?.as_object()? {
        let value = x.get("Value")?.as_f64()?;
        let nominal = x.get("Nominal").and_then(|n| n.as_f64()).unwrap_or(1.0);
        if value > 0.0 && nominal > 0.0 {
            out.insert(code.clone(), value / nominal);
        }
    }
    let date = v.get("Date").and_then(|d| d.as_str()).unwrap_or("").get(..10).unwrap_or("").to_string();
    (!out.is_empty()).then_some((out, date))
}

/// open.er-api.com: сколько единиц валюты за 1 рубль → переворачиваем
pub fn parse_er(v: &Value) -> Option<(BTreeMap<String, f64>, String)> {
    let mut out = BTreeMap::new();
    for (code, x) in v.get("rates")?.as_object()? {
        if let Some(per_rub) = x.as_f64().filter(|r| *r > 0.0) {
            out.insert(code.clone(), 1.0 / per_rub);
        }
    }
    let date = v.get("time_last_update_utc").and_then(|d| d.as_str()).unwrap_or("").to_string();
    (!out.is_empty()).then_some((out, date))
}

fn download() -> Result<(BTreeMap<String, f64>, String), String> {
    let a = agent();
    let get = |url: &str| -> Result<Value, String> { a.get(url).call().map_err(|e| e.to_string())?.into_json::<Value>().map_err(|e| e.to_string()) };
    let cbr = get("https://www.cbr-xml-daily.ru/daily_json.js");
    if let Some((r, d)) = cbr.as_ref().ok().and_then(parse_cbr) {
        return Ok((r, format!("ЦБ РФ на {d}")));
    }
    match get("https://open.er-api.com/v6/latest/RUB") {
        Ok(v) => parse_er(&v).map(|(r, _)| (r, "open.er-api.com".to_string())).ok_or_else(|| "сервис курсов ответил непонятно".into()),
        Err(e) => Err(format!("{}; запасной сервис: {e}", cbr.err().unwrap_or_default())),
    }
}

/// Обновить курсы сейчас (в фоне). Меняются только валюты, которые уже есть в списке.
pub fn update_now(core: &Shared, ctx: &eframe::egui::Context) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    // окно может держать core прямо сейчас — всё, что под замком, делаем уже в потоке
    let (core, ctx) = (core.clone(), ctx.clone());
    std::thread::spawn(move || {
        core.lock().unwrap().rates_msg = "обновляю…".into();
        ctx.request_repaint();
        let res = download();
        let mut c = core.lock().unwrap();
        match res {
            Ok((rates, source)) => {
                let mut changed = vec![];
                let codes: Vec<String> = c.cfg.stats.rates.keys().cloned().collect();
                for code in codes.iter().filter(|k| k.as_str() != "RUB") {
                    if let Some(v) = rates.get(code) {
                        let v = (v * 10000.0).round() / 10000.0;
                        c.cfg.stats.rates.insert(code.clone(), v);
                        changed.push(format!("{code} {v}"));
                    }
                }
                c.cfg.stats.rates.insert("RUB".into(), 1.0);
                c.cfg.stats.rates_at = now();
                c.cfg.stats.rates_source = source.clone();
                c.rates_msg.clear();
                c.save_config();
                log(&format!("Курсы обновлены ({source}): {}", changed.join(", ")));
            }
            Err(e) => {
                c.rates_msg = "не удалось обновить — нет связи с сервисом курсов, попробую позже".into();
                log(&format!("Курсы: не удалось обновить: {e}"));
            }
        }
        BUSY.store(false, Ordering::SeqCst);
        ctx.request_repaint();
    });
}

/// Следить в фоне: если включено автообновление и прошла неделя — обновить
pub fn watch(core: Shared, ctx: eframe::egui::Context) {
    std::thread::spawn(move || loop {
        let (auto, at) = {
            let c = core.lock().unwrap();
            (c.cfg.stats.auto_rates, c.cfg.stats.rates_at)
        };
        if auto && now() - at > WEEK {
            update_now(&core, &ctx);
        }
        // при неудаче повторит через час
        std::thread::sleep(Duration::from_secs(3600));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_sources() {
        let cbr: Value = serde_json::from_str(
            r#"{"Date":"2026-12-03T11:30:00+03:00","Valute":{"USD":{"Nominal":1,"Value":81.5},"UAH":{"Nominal":10,"Value":19.6},"EUR":{"Nominal":1,"Value":95.25}}}"#,
        )
        .unwrap();
        let (r, d) = parse_cbr(&cbr).unwrap();
        assert_eq!(d, "2026-12-03");
        assert!((r["UAH"] - 1.96).abs() < 1e-9);
        assert_eq!(r["USD"], 81.5);
        let er: Value = serde_json::from_str(r#"{"rates":{"RUB":1,"USD":0.0125,"UAH":0.5}}"#).unwrap();
        let (r, _) = parse_er(&er).unwrap();
        assert!((r["USD"] - 80.0).abs() < 1e-9);
        assert!((r["UAH"] - 2.0).abs() < 1e-9);
    }
}
