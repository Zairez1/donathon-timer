//! Локальный сервер для OBS (источник «Браузер») и опрос DonatePay / Donatello.

use crate::core::{log, now, Shared, SvcStatus};
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

static OVERLAY_HTML: &str = include_str!("../assets/overlay.html");
static FONTS_JS: &str = include_str!("../assets/fonts.js");
static SHOW_HOOK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Что делать, когда exe запустили второй раз (показать окно уже запущенной программы)
pub fn set_show_hook(f: Box<dyn Fn() + Send + Sync>) {
    let _ = SHOW_HOOK.set(f);
}

// ------------------------------------------------------------------ сервер для OBS

pub fn start_server(core: Shared, port: u16) -> Result<(), String> {
    let server = tiny_http::Server::http(format!("127.0.0.1:{port}")).map_err(|e| e.to_string())?;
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

pub fn start_pollers(core: Shared) {
    thread::spawn(move || {
        let agent = agent();
        let mut next = [0.0f64; 2];
        loop {
            for i in 0..2 {
                let (svc, poked) = {
                    let mut c = core.lock().unwrap();
                    let p = std::mem::take(&mut c.poke[i]);
                    (if i == 0 { c.cfg.donatepay.clone() } else { c.cfg.donatello.clone() }, p)
                };
                let token = svc.token.trim().to_string();
                if !svc.enabled || token.is_empty() {
                    core.lock().unwrap().status[i] = SvcStatus::default();
                    next[i] = 0.0;
                    continue;
                }
                let t = now();
                if poked {
                    next[i] = next[i].min(t + if i == 0 { 2.0 } else { 0.0 });
                }
                if t < next[i] {
                    continue;
                }
                // DonatePay разрешает 1 запрос в 20 секунд
                next[i] = t + if i == 0 { 20.0 } else { 10.0 };
                let r = if i == 0 { poll_donatepay(&agent, &core, &token) } else { poll_donatello(&agent, &core, &token) };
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
                        s.ok = Some(false);
                        s.error = e.clone();
                        log(&format!("[{}] ошибка: {e}", if i == 0 { "DonatePay" } else { "Donatello" }));
                    }
                }
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}
