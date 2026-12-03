//! Статистика донатона: суммы по сервисам и валютам, комиссии, топ донатеров, события Twitch.
//! Копится всё время донатона (список донатов хранит только последние 100, статистика — всё).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Money {
    pub count: u64,
    pub sum: f64,
    pub max: f64,
}

/// Накопленное (лежит в state.json)
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Stats {
    /// когда начат подсчёт (unix-время)
    pub since: f64,
    /// "Сервис|ВАЛЮТА" → сколько донатов и на какую сумму
    pub money: BTreeMap<String, Money>,
    /// имя → валюта → сумма
    pub donors: BTreeMap<String, BTreeMap<String, f64>>,
    /// события Twitch: sub, prime, gift, upgrade, follow, raid, raid_viewers, bits, points
    pub twitch: BTreeMap<String, u64>,
    /// источник → добавлено секунд
    pub seconds: BTreeMap<String, f64>,
}

/// Настройки подсчёта (лежат в config.json)
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct StatsCfg {
    /// в какой валюте считать «итого»
    pub base: String,
    /// сколько единиц base стоит 1 единица валюты
    pub rates: BTreeMap<String, f64>,
    /// комиссия сервиса, % (сервис → %)
    pub fees: BTreeMap<String, f64>,
    /// сколько получает стример с одной подписки Twitch, $
    pub sub_usd: f64,
    /// раз в неделю брать курсы из интернета
    pub auto_rates: bool,
    /// когда курсы обновлялись (unix-время), 0 — ни разу
    pub rates_at: f64,
    /// откуда взяты: «ЦБ РФ на 2026-12-03»
    pub rates_source: String,
}

impl Default for StatsCfg {
    fn default() -> Self {
        let rates = [("RUB", 1.0), ("UAH", 2.0), ("USD", 80.0), ("EUR", 90.0)].iter().map(|(k, v)| (k.to_string(), *v)).collect();
        // примерные значения — у каждого сервиса и способа оплаты свои, пользователь правит под себя
        let fees = [("DonatePay", 5.0), ("Donatello", 5.0), ("DonationAlerts", 7.0), ("StreamElements", 3.5), ("Monobank", 0.0)]
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        StatsCfg { base: "RUB".into(), rates, fees, sub_usd: 2.5, auto_rates: true, rates_at: 0.0, rates_source: String::new() }
    }
}

pub const TEST_SOURCE: &str = "Тест";

impl Stats {
    pub fn add_donation(&mut self, source: &str, name: &str, amount: f64, currency: &str, seconds: f64, now: f64) {
        if self.since == 0.0 {
            self.since = now;
        }
        let m = self.money.entry(format!("{source}|{currency}")).or_default();
        m.count += 1;
        m.sum += amount;
        m.max = m.max.max(amount);
        let d = self.donors.entry(name.to_string()).or_default();
        *d.entry(currency.to_string()).or_default() += amount;
        // не даём файлу разрастаться бесконечно: если донатеров очень много, мелкие уходят
        if self.donors.len() > 2000 {
            if let Some(k) = self
                .donors
                .iter()
                .min_by(|a, b| a.1.values().sum::<f64>().total_cmp(&b.1.values().sum::<f64>()))
                .map(|(k, _)| k.clone())
            {
                self.donors.remove(&k);
            }
        }
        *self.seconds.entry(source.to_string()).or_default() += seconds;
    }

    pub fn add_twitch(&mut self, kind: &str, extra: Option<(&str, u64)>, seconds: f64, now: f64) {
        if self.since == 0.0 {
            self.since = now;
        }
        *self.twitch.entry(kind.to_string()).or_default() += 1;
        if let Some((k, n)) = extra {
            *self.twitch.entry(k.to_string()).or_default() += n;
        }
        *self.seconds.entry("Twitch".to_string()).or_default() += seconds;
    }
}

/// Одна строка таблицы «по сервисам»
pub struct Row {
    pub source: String,
    pub currency: String,
    pub money: Money,
    pub fee: f64,
    pub net: f64,
    /// в базовой валюте
    pub gross_base: f64,
}

pub struct Report {
    pub rows: Vec<Row>,
    pub count: u64,
    pub gross: f64,
    pub net: f64,
    /// валюты без курса — в «итого» не попали
    pub no_rate: Vec<String>,
    pub top: Vec<(String, f64)>,
    pub bits_usd: f64,
    pub subs: u64,
    pub subs_usd: f64,
}

pub fn fee_for(cfg: &StatsCfg, source: &str) -> f64 {
    cfg.fees.get(source).copied().unwrap_or(0.0).clamp(0.0, 100.0)
}

pub fn to_base(cfg: &StatsCfg, amount: f64, cur: &str) -> Option<f64> {
    if cur == cfg.base {
        return Some(amount);
    }
    cfg.rates.get(cur).filter(|r| **r > 0.0).map(|r| amount * r / cfg.rates.get(&cfg.base).copied().filter(|b| *b > 0.0).unwrap_or(1.0))
}

pub fn report(s: &Stats, cfg: &StatsCfg) -> Report {
    let mut rows = vec![];
    let (mut count, mut gross, mut net) = (0, 0.0, 0.0);
    let mut no_rate = vec![];
    for (k, m) in &s.money {
        let (source, cur) = k.split_once('|').unwrap_or((k, ""));
        let fee = fee_for(cfg, source);
        let n = m.sum * (1.0 - fee / 100.0);
        let gb = to_base(cfg, m.sum, cur);
        if gb.is_none() && !no_rate.contains(&cur.to_string()) {
            no_rate.push(cur.to_string());
        }
        let gb = gb.unwrap_or(0.0);
        count += m.count;
        gross += gb;
        net += gb * (1.0 - fee / 100.0);
        rows.push(Row { source: source.into(), currency: cur.into(), money: *m, fee, net: n, gross_base: gb });
    }
    rows.sort_by(|a, b| b.gross_base.total_cmp(&a.gross_base));
    let mut top: Vec<(String, f64)> = s
        .donors
        .iter()
        .map(|(name, by)| (name.clone(), by.iter().filter_map(|(c, v)| to_base(cfg, *v, c)).sum::<f64>()))
        .filter(|(_, v)| *v > 0.0)
        .collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    top.truncate(10);
    let g = |k: &str| s.twitch.get(k).copied().unwrap_or(0);
    let subs = g("sub") + g("prime") + g("gift") + g("upgrade");
    Report {
        rows,
        count,
        gross,
        net,
        no_rate,
        top,
        // стример получает $0.01 за бит
        bits_usd: g("bits") as f64 * 0.01,
        subs,
        subs_usd: subs as f64 * cfg.sub_usd.max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_sums_fees_and_rates() {
        let mut s = Stats::default();
        s.add_donation("DonationAlerts", "Вася", 1000.0, "RUB", 600.0, 1.0);
        s.add_donation("DonationAlerts", "Вася", 500.0, "RUB", 300.0, 2.0);
        s.add_donation("Donatello", "Петя", 100.0, "UAH", 120.0, 3.0);
        s.add_donation("StreamElements", "John", 5.0, "GBP", 60.0, 4.0);
        s.add_twitch("sub", None, 300.0, 5.0);
        s.add_twitch("cheers", Some(("bits", 500)), 300.0, 6.0);
        let mut cfg = StatsCfg::default();
        cfg.fees.insert("DonationAlerts".into(), 10.0);
        cfg.fees.insert("Donatello".into(), 0.0);
        cfg.rates.insert("UAH".into(), 2.0);
        let r = report(&s, &cfg);
        assert_eq!(s.since, 1.0);
        assert_eq!(r.count, 4);
        let da = r.rows.iter().find(|x| x.source == "DonationAlerts").unwrap();
        assert_eq!(da.money.count, 2);
        assert_eq!(da.money.sum, 1500.0);
        assert_eq!(da.money.max, 1000.0);
        assert!((da.net - 1350.0).abs() < 1e-9);
        // 1500 ₽ + 100 ₴ × 2 = 1700 ₽ до комиссий, 1350 + 200 = 1550 после; GBP без курса — отдельно
        assert!((r.gross - 1700.0).abs() < 1e-9);
        assert!((r.net - 1550.0).abs() < 1e-9);
        assert_eq!(r.no_rate, vec!["GBP".to_string()]);
        assert_eq!(r.top[0], ("Вася".to_string(), 1500.0));
        assert_eq!(r.subs, 1);
        assert!((r.bits_usd - 5.0).abs() < 1e-9);
        assert_eq!(s.seconds["Twitch"], 600.0);
    }

    #[test]
    fn base_currency_switch() {
        let mut cfg = StatsCfg::default();
        cfg.base = "USD".into();
        // 800 ₽ при курсе 80 ₽ за $ = 10 $
        assert!((to_base(&cfg, 800.0, "RUB").unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(to_base(&cfg, 3.0, "USD"), Some(3.0));
    }
}
