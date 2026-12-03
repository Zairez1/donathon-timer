//! Локальный сервер для OBS (источник «Браузер») и опрос DonatePay / Donatello.

use crate::core::{log, now, Shared, SvcStatus};
use crate::services::*;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

static OVERLAY_HTML: &str = include_str!("../assets/overlay.html");
static FONTS_JS: &str = include_str!("../assets/fonts.js");
static SHOW_HOOK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static PORT: OnceLock<u16> = OnceLock::new();

/// Что делать, когда exe запустили второй раз (показать окно уже запущенной программы)
pub fn set_show_hook(f: Box<dyn Fn() + Send + Sync>) {
    let _ = SHOW_HOOK.set(f);
}

/// Значение параметра из строки запроса (с раскодированием %XX и +)
pub fn qparam(query: &str, key: &str) -> Option<String> {
    let v = query.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|r| r.strip_prefix('=')))?;
    let b = v.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                out.push(hex(b[i + 1]).unwrap() * 16 + hex(b[i + 2]).unwrap());
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

// ------------------------------------------------------------------ сервер для OBS

pub fn start_server(core: Shared, port: u16) -> Result<(), String> {
    let server = tiny_http::Server::http(format!("127.0.0.1:{port}")).map_err(|e| e.to_string())?;
    let _ = PORT.set(port);
    thread::spawn(move || {
        for req in server.incoming_requests() {
            handle(&core, req);
        }
    });
    Ok(())
}

fn respond(req: tiny_http::Request, code: u16, ctype: &str, body: String) {
    let resp = tiny_http::Response::from_string(body)
        .with_status_code(code)
        .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], ctype.as_bytes()).unwrap())
        .with_header(tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap());
    let _ = req.respond(resp);
}

fn handle(core: &Shared, req: tiny_http::Request) {
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    match path {
        "/" | "/overlay" => respond(req, 200, "text/html; charset=utf-8", OVERLAY_HTML.to_string()),
        "/fonts.js" => respond(req, 200, "application/javascript; charset=utf-8", FONTS_JS.to_string()),
        "/api/state" => {
            let since: u64 = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("since="))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let body = {
                let c = core.lock().unwrap();
                json!({
                    "remaining": c.remaining(),
                    "running": c.st.running,
                    "total_added": c.st.total_added,
                    "event_seq": c.st.event_seq,
                    "events": c.st.events.iter().filter(|e| e.id > since).collect::<Vec<_>>(),
                    "overlay": c.cfg.overlay,
                })
            };
            respond(req, 200, "application/json; charset=utf-8", body.to_string())
        }
        "/twitch" => respond(req, 200, "text/html; charset=utf-8", crate::twitch::callback_page()),
        "/api/twitch_token" => {
            let body = crate::twitch::token_callback(core, query);
            respond(req, 200, "text/html; charset=utf-8", body)
        }
        "/da" => {
            let body = da_callback(core, query);
            respond(req, 200, "text/html; charset=utf-8", body)
        }
        "/api/show" => {
            if let Some(f) = SHOW_HOOK.get() {
                f();
            }
            respond(req, 200, "application/json", "{\"ok\":true}".into())
        }
        // выключение для установщика; свой заголовок — чтобы чужая веб-страница не могла дёрнуть
        "/api/quit" if req.headers().iter().any(|h| h.field.equiv("X-Donathon") ) => {
            core.lock().unwrap().save_state();
            log("Выключен установщиком");
            respond(req, 200, "application/json", "{\"ok\":true}".into());
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(200));
                std::process::exit(0);
            });
        }
        _ => respond(req, 404, "application/json", "{\"error\":\"not found\"}".into()),
    }
}

// ------------------------------------------------------------------ опрос сервисов

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).user_agent("DonathonTimer/2.0");
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

fn get_json(req: ureq::Request) -> Result<Value, String> {
    match req.set("Accept", "application/json").call() {
        Ok(r) => r.into_json::<Value>().map_err(|e| format!("непонятный ответ сервиса: {e}")),
        Err(ureq::Error::Status(code, r)) => {
            let body: String = r.into_string().unwrap_or_default().chars().take(200).collect();
            Err(match code {
                401 | 403 => format!("неверный ключ (HTTP {code})"),
                429 => "слишком частые запросы (HTTP 429), подожду".into(),
                _ => format!("HTTP {code} {body}"),
            })
        }
        Err(e) => Err(format!("нет соединения: {e}")),
    }
}

fn to_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.replace(',', ".").replace(' ', "").parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn to_i64(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn str_of(v: &Value) -> Option<String> {
    v.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn token_hash(t: &str) -> String {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn poll_donatepay(agent: &ureq::Agent, core: &Shared, token: &str) -> Result<usize, String> {
    let th = token_hash(token);
    {
        let mut c = core.lock().unwrap();
        if c.st.dp_token_hash != th {
            c.st.dp_token_hash = th;
            c.st.dp_last_id = None;
        }
    }
    let j = get_json(
        agent
            .get("https://donatepay.ru/api/v1/transactions")
            .query("access_token", token)
            .query("type", "donation")
            .query("status", "success")
            .query("limit", "25")
            .query("order", "DESC"),
    )?;
    if j.get("status").and_then(|v| v.as_str()) != Some("success") {
        return Err(str_of(&j["message"]).unwrap_or_else(|| j.to_string().chars().take(200).collect()));
    }
    let items = j.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default();

    let mut c = core.lock().unwrap();
    let Some(last) = c.st.dp_last_id else {
        // первый запуск с этим ключом: старые донаты не считаем
        c.st.dp_last_id = Some(items.iter().map(|it| to_i64(&it["id"])).max().unwrap_or(0));
        c.save_state();
        return Ok(0);
    };
    let mut new: Vec<&Value> = items.iter().filter(|it| to_i64(&it["id"]) > last).collect();
    new.sort_by_key(|it| to_i64(&it["id"]));
    for it in &new {
        let vars = match &it["vars"] {
            Value::Object(_) => it["vars"].clone(),
            Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        let name = str_of(&vars["name"]).or_else(|| str_of(&it["what"])).unwrap_or_else(|| "Аноним".into());
        let msg = str_of(&vars["comment"]).or_else(|| str_of(&it["comment"])).unwrap_or_default();
        c.handle_donation("DonatePay", &name, to_f64(&it["sum"]), "RUB", &msg);
        let id = to_i64(&it["id"]);
        c.st.dp_last_id = Some(c.st.dp_last_id.unwrap_or(0).max(id));
    }
    c.save_state();
    Ok(new.len())
}

fn pub_id(it: &Value) -> String {
    str_of(&it["pubId"]).unwrap_or_else(|| it["pubId"].to_string())
}

fn poll_donatello(agent: &ureq::Agent, core: &Shared, token: &str) -> Result<usize, String> {
    let th = token_hash(token);
    {
        let mut c = core.lock().unwrap();
        if c.st.dl_token_hash != th {
            c.st.dl_token_hash = th;
            c.st.dl_seen.clear();
            c.st.dl_init = false;
        }
    }
    let j = get_json(
        agent.get("https://donatello.to/api/v1/donates").query("page", "0").query("size", "25").set("X-Token", token),
    )?;
    let items = j
        .get("content")
        .and_then(|v| v.as_array())
        .cloned()
        .ok_or_else(|| j.to_string().chars().take(200).collect::<String>())?;

    let mut c = core.lock().unwrap();
    if !c.st.dl_init {
        c.st.dl_seen = items.iter().map(pub_id).take(300).collect();
        c.st.dl_init = true;
        c.save_state();
        return Ok(0);
    }
    let new: Vec<&Value> = items.iter().filter(|it| !c.st.dl_seen.contains(&pub_id(it))).collect();
    // сервис отдаёт сначала новые — обрабатываем от старых к новым
    for it in new.iter().rev() {
        let name = str_of(&it["clientName"]).unwrap_or_else(|| "Аноним".into());
        let cur = str_of(&it["currency"]).unwrap_or_else(|| "UAH".into());
        let msg = str_of(&it["message"]).unwrap_or_default();
        c.handle_donation("Donatello", &name, to_f64(&it["amount"]), &cur, &msg);
        c.st.dl_seen.insert(0, pub_id(it));
    }
    c.st.dl_seen.truncate(300);
    c.save_state();
    Ok(new.len())
}


// ------------------------------------------------------------------ новые сервисы

/// Кэш между опросами (id канала, банки, аккаунта) — сбрасывается при смене ключа
#[derive(Default)]
struct Ctx {
    se_channel: Option<String>,
    mono_jar: Option<(String, String, String)>, // (id, название, валюта)
    da_user: Option<String>,
}

type Item = (String, String, f64, String, String);

fn bearer(req: ureq::Request, token: &str) -> ureq::Request {
    req.set("Authorization", &format!("Bearer {token}"))
}

// --- StreamElements
fn poll_streamelements(agent: &ureq::Agent, core: &Shared, ctx: &mut Ctx, token: &str) -> Result<usize, String> {
    if ctx.se_channel.is_none() {
        let me = get_json(bearer(agent.get("https://api.streamelements.com/kappa/v2/channels/me"), token))?;
        let id = str_of(&me["_id"]).ok_or("не удалось узнать канал — проверь JWT-токен")?;
        let name = str_of(&me["displayName"]).or_else(|| str_of(&me["username"])).unwrap_or_default();
        core.lock().unwrap().status[STREAMELEMENTS].detail = name;
        ctx.se_channel = Some(id);
    }
    let ch = ctx.se_channel.clone().unwrap();
    let j = get_json(
        bearer(agent.get(&format!("https://api.streamelements.com/kappa/v2/tips/{ch}")), token)
            .query("limit", "25")
            .query("offset", "0")
            .query("sort", "-createdAt"),
    )?;
    let docs = j["docs"].as_array().cloned().ok_or_else(|| j.to_string().chars().take(200).collect::<String>())?;
    let items: Vec<Item> = docs
        .iter()
        .map(|d| {
            let don = &d["donation"];
            (
                str_of(&d["_id"]).unwrap_or_default(),
                str_of(&don["user"]["username"]).unwrap_or_else(|| "Аноним".into()),
                to_f64(&don["amount"]),
                str_of(&don["currency"]).unwrap_or_else(|| "USD".into()),
                str_of(&don["message"]).unwrap_or_default(),
            )
        })
        .collect();
    Ok(core.lock().unwrap().take_new("StreamElements", "streamelements", &token_hash(&ch), &items))
}

// --- Monobank (пополнения банки)
fn mono_currency(code: i64) -> &'static str {
    match code {
        840 => "USD",
        978 => "EUR",
        _ => "UAH",
    }
}

fn poll_monobank(agent: &ureq::Agent, core: &Shared, ctx: &mut Ctx, token: &str, want: &str) -> Result<usize, String> {
    if ctx.mono_jar.is_none() {
        let info = get_json(agent.get("https://api.monobank.ua/personal/client-info").set("X-Token", token))?;
        let jars = info["jars"].as_array().cloned().unwrap_or_default();
        if jars.is_empty() {
            return Err("в этом аккаунте нет банок — создай банку в приложении monobank".into());
        }
        let want = want.trim().to_lowercase();
        let jar = jars
            .iter()
            .find(|j| !want.is_empty() && str_of(&j["title"]).unwrap_or_default().to_lowercase().contains(&want))
            .or_else(|| if want.is_empty() { jars.first() } else { None })
            .ok_or_else(|| {
                let names: Vec<String> = jars.iter().filter_map(|j| str_of(&j["title"])).collect();
                format!("банка «{want}» не найдена. Есть: {}", names.join(", "))
            })?;
        let id = str_of(&jar["id"]).ok_or("у банки нет id")?;
        let title = str_of(&jar["title"]).unwrap_or_else(|| "банка".into());
        core.lock().unwrap().status[MONOBANK].detail = format!("банка «{title}»");
        ctx.mono_jar = Some((id, title, mono_currency(to_i64(&jar["currencyCode"])).into()));
        // client-info и выписка — разные лимиты, но не спешим: выписку возьмём в следующий раз
        return Ok(0);
    }
    let (jar, _, _) = ctx.mono_jar.clone().unwrap();
    let from = (now() - 3.0 * 86400.0) as i64;
    let j = get_json(agent.get(&format!("https://api.monobank.ua/personal/statement/{jar}/{from}")).set("X-Token", token))?;
    let rows = j.as_array().cloned().ok_or_else(|| j.to_string().chars().take(200).collect::<String>())?;
    let items: Vec<Item> = rows
        .iter()
        .filter(|r| to_i64(&r["amount"]) > 0)
        .map(|r| {
            let desc = str_of(&r["description"]).unwrap_or_default();
            let name = ["Від: ", "От: ", "From: "].iter().find_map(|p| desc.strip_prefix(p)).unwrap_or(&desc).trim().to_string();
            (
                str_of(&r["id"]).unwrap_or_default(),
                if name.is_empty() { "Аноним".into() } else { name },
                to_i64(&r["amount"]) as f64 / 100.0,
                mono_currency(to_i64(&r["currencyCode"])).to_string(),
                str_of(&r["comment"]).unwrap_or_default(),
            )
        })
        .collect();
    Ok(core.lock().unwrap().take_new("Monobank", "monobank", &token_hash(&jar), &items))
}

// --- DonationAlerts (OAuth через своё приложение пользователя)
pub const DA_SCOPES: &str = "oauth-user-show oauth-donation-index";

pub fn da_redirect(port: u16) -> String {
    format!("http://127.0.0.1:{port}/da")
}

pub fn da_auth_url(client_id: &str, port: u16, state: &str) -> String {
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    format!(
        "https://www.donationalerts.com/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&scope={}&state={}",
        enc(client_id.trim()),
        enc(&da_redirect(port)),
        enc(DA_SCOPES),
        enc(state)
    )
}

/// Обмен кода (или refresh-токена) на токены; сохраняет их в настройках
fn da_token_request(core: &Shared, form: &[(&str, &str)]) -> Result<(), String> {
    let r = agent().post("https://www.donationalerts.com/oauth/token").set("Accept", "application/json").send_form(form);
    let j: Value = match r {
        Ok(r) => r.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(code, r)) => {
            let body: String = r.into_string().unwrap_or_default().chars().take(200).collect();
            return Err(match code {
                400 | 401 => format!("DonationAlerts не принял ID/API-ключ приложения или ссылку перенаправления ({body})"),
                _ => format!("HTTP {code} {body}"),
            });
        }
        Err(e) => return Err(format!("нет соединения: {e}")),
    };
    let access = str_of(&j["access_token"]).ok_or_else(|| format!("нет токена в ответе: {}", j.to_string().chars().take(200).collect::<String>()))?;
    let mut c = core.lock().unwrap();
    let s = &mut c.cfg.donationalerts;
    s.token = access;
    if let Some(rt) = str_of(&j["refresh_token"]) {
        s.refresh_token = rt;
    }
    s.expires_at = now() + j["expires_in"].as_f64().unwrap_or(3600.0);
    s.enabled = true;
    c.poke[DONATIONALERTS] = true;
    c.save_config();
    Ok(())
}

fn da_refresh(core: &Shared) -> Result<String, String> {
    let s = core.lock().unwrap().cfg.donationalerts.clone();
    if s.refresh_token.is_empty() {
        return Err("вход устарел — нажми «Войти через DonationAlerts» ещё раз".into());
    }
    da_token_request(
        core,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &s.refresh_token),
            ("client_id", s.client_id.trim()),
            ("client_secret", s.client_secret.trim()),
            ("scope", DA_SCOPES),
        ],
    )
    .map_err(|e| format!("не удалось продлить вход ({e}) — войди ещё раз"))?;
    log("[DonationAlerts] вход продлён");
    Ok(core.lock().unwrap().cfg.donationalerts.token.clone())
}

fn poll_donationalerts(agent: &ureq::Agent, core: &Shared, ctx: &mut Ctx) -> Result<usize, String> {
    let s = core.lock().unwrap().cfg.donationalerts.clone();
    let mut token = s.token.clone();
    if s.expires_at > 0.0 && now() > s.expires_at - 300.0 {
        token = da_refresh(core)?;
    }
    let get = |token: &str, url: &str| get_json(bearer(agent.get(url), token));
    let mut call = |url: &str| -> Result<Value, String> {
        match get(&token, url) {
            Err(e) if e.contains("401") => {
                token = da_refresh(core)?;
                get(&token, url)
            }
            r => r,
        }
    };
    if ctx.da_user.is_none() {
        let u = call("https://www.donationalerts.com/api/v1/user/oauth")?;
        let id = u["data"]["id"].to_string();
        let name = str_of(&u["data"]["name"]).or_else(|| str_of(&u["data"]["code"])).unwrap_or_default();
        core.lock().unwrap().status[DONATIONALERTS].detail = name;
        ctx.da_user = Some(id);
    }
    let j = call("https://www.donationalerts.com/api/v1/alerts/donations")?;
    let data = j["data"].as_array().cloned().ok_or_else(|| j.to_string().chars().take(200).collect::<String>())?;
    let items: Vec<Item> = data
        .iter()
        .map(|d| {
            (
                d["id"].to_string(),
                str_of(&d["username"]).unwrap_or_else(|| "Аноним".into()),
                to_f64(&d["amount"]),
                str_of(&d["currency"]).unwrap_or_else(|| "RUB".into()),
                str_of(&d["message"]).unwrap_or_default(),
            )
        })
        .collect();
    let user = ctx.da_user.clone().unwrap_or_default();
    Ok(core.lock().unwrap().take_new("DonationAlerts", "donationalerts", &token_hash(&user), &items))
}

/// Страница, на которую DonationAlerts возвращает после входа
pub fn da_callback(core: &Shared, query: &str) -> String {
    let param = |k: &str| {
        query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}="))).map(|v| {
            let mut out = Vec::new();
            let b = v.as_bytes();
            let mut i = 0;
            while i < b.len() {
                let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
                match b[i] {
                    b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                        out.push(hex(b[i + 1]).unwrap() * 16 + hex(b[i + 2]).unwrap());
                        i += 3;
                    }
                    b'+' => {
                        out.push(b' ');
                        i += 1;
                    }
                    c => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
            String::from_utf8_lossy(&out).into_owned()
        })
    };
    let page = |ok: bool, text: &str| {
        format!(
            "<!doctype html><meta charset=utf-8><title>Donathon Timer</title><body style=\"font-family:Segoe UI,sans-serif;background:#16171d;color:#eee;display:grid;place-items:center;height:90vh\"><div style=\"text-align:center\"><div style=\"font-size:64px\">{}</div><h2>{}</h2><p style=\"color:#999\">Эту вкладку можно закрыть.</p></div>",
            if ok { "✅" } else { "⚠️" },
            text
        )
    };
    let (expected, svc) = {
        let c = core.lock().unwrap();
        (c.da_state.clone(), c.cfg.donationalerts.clone())
    };
    if let Some(err) = param("error") {
        return page(false, &format!("DonationAlerts: {err}"));
    }
    let (Some(code), Some(state)) = (param("code"), param("state")) else {
        return page(false, "Нет кода входа — попробуй ещё раз из программы.");
    };
    if expected.is_empty() || state != expected {
        return page(false, "Ссылка устарела — нажми «Войти через DonationAlerts» в программе ещё раз.");
    }
    let port = PORT.get().copied().unwrap_or(17890);
    let r = da_token_request(
        core,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", svc.client_id.trim()),
            ("client_secret", svc.client_secret.trim()),
            ("redirect_uri", &da_redirect(port)),
            ("code", &code),
        ],
    );
    match r {
        Ok(()) => {
            core.lock().unwrap().da_state.clear();
            log("[DonationAlerts] вход выполнен");
            page(true, "DonationAlerts подключён!")
        }
        Err(e) => {
            log(&format!("[DonationAlerts] вход не удался: {e}"));
            page(false, &format!("Не получилось: {e}"))
        }
    }
}

// ------------------------------------------------------------------ цикл опроса

pub fn start_pollers(core: Shared) {
    thread::spawn(move || {
        let agent = agent();
        let mut next = [0.0f64; COUNT];
        let mut ctx = Ctx::default();
        loop {
            for i in 0..COUNT {
                let (svc, poked) = {
                    let mut c = core.lock().unwrap();
                    let p = std::mem::take(&mut c.poke[i]);
                    (c.cfg.svc(i).clone(), p)
                };
                let token = svc.token.trim().to_string();
                if poked {
                    match i {
                        STREAMELEMENTS => ctx.se_channel = None,
                        MONOBANK => ctx.mono_jar = None,
                        DONATIONALERTS => ctx.da_user = None,
                        _ => {}
                    }
                }
                if !svc.enabled || token.is_empty() {
                    let mut c = core.lock().unwrap();
                    c.status[i] = SvcStatus::default();
                    next[i] = 0.0;
                    continue;
                }
                let t = now();
                if poked {
                    // DonatePay и Monobank строго ограничивают частоту запросов
                    next[i] = next[i].min(t + if i == DONATEPAY { 2.0 } else { 0.0 });
                }
                if t < next[i] {
                    continue;
                }
                next[i] = t + SERVICES[i].interval;
                let r = match i {
                    DONATEPAY => poll_donatepay(&agent, &core, &token),
                    DONATELLO => poll_donatello(&agent, &core, &token),
                    DONATIONALERTS => poll_donationalerts(&agent, &core, &mut ctx),
                    STREAMELEMENTS => poll_streamelements(&agent, &core, &mut ctx, &token),
                    _ => poll_monobank(&agent, &core, &mut ctx, &token, &svc.account),
                };
                let mut c = core.lock().unwrap();
                let s = &mut c.status[i];
                s.last = now();
                match r {
                    Ok(n) => {
                        s.ok = Some(true);
                        s.error.clear();
                        s.count += n as u32;
                    }
                    Err(e) => {
                        // монобанк при 429 просто ждёт следующей минуты
                        if i == MONOBANK && e.contains("429") {
                            continue;
                        }
                        s.ok = Some(false);
                        s.error = e.clone();
                        log(&format!("[{}] ошибка: {e}", SERVICES[i].name));
                    }
                }
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}