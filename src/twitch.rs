//! Twitch: подписки, подарки, Prime, рейды и биты — из чата канала (анонимно, нужен только логин канала);
//! фолловеры и баллы канала — через EventSub (нужен вход аккаунтом канала через своё приложение Twitch).

use crate::core::{log, now, Shared, SvcStatus, TwEvent};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const SCOPES: &str = "moderator:read:followers channel:read:redemptions";

// ------------------------------------------------------------------ разбор чата (IRC)

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('s') => out.push(' '),
                Some(':') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some('r') => out.push('\r'),
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Разобрать строку чата. Возвращает событие и имя зрителя.
pub fn parse_irc(line: &str) -> Option<(TwEvent, String)> {
    let line = line.trim_end();
    let (tags_raw, rest) = match line.strip_prefix('@') {
        Some(l) => l.split_once(' ')?,
        None => ("", line),
    };
    let tags: HashMap<&str, String> = tags_raw.split(';').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k, unescape(v))).collect();
    let tag = |k: &str| tags.get(k).cloned().unwrap_or_default();
    let num = |k: &str| tag(k).trim().parse::<u64>().unwrap_or(0);
    let rest = rest.strip_prefix(':').map(|r| r.split_once(' ').map(|x| x.1).unwrap_or("")).unwrap_or(rest);
    let cmd = rest.split(' ').next().unwrap_or("");
    let name = {
        let d = tag("display-name");
        if d.is_empty() { tag("login") } else { d }
    };
    match cmd {
        "USERNOTICE" => {
            let months = num("msg-param-cumulative-months").max(1) as u32;
            let ev = match tag("msg-id").as_str() {
                "sub" | "resub" => {
                    let plan = tag("msg-param-sub-plan");
                    if plan.eq_ignore_ascii_case("prime") {
                        TwEvent::Prime { months }
                    } else {
                        TwEvent::PaidSub { tier: plan, months }
                    }
                }
                "subgift" | "anonsubgift" => {
                    let to = tag("msg-param-recipient-display-name");
                    let ev = TwEvent::Gift { to };
                    return Some((ev, if tag("msg-id") == "anonsubgift" { "Аноним".into() } else { name }));
                }
                "giftpaidupgrade" | "anongiftpaidupgrade" => TwEvent::GiftUpgrade,
                "primepaidupgrade" => TwEvent::PaidSub { tier: tag("msg-param-sub-plan"), months: 1 },
                "raid" => {
                    let n = tag("msg-param-displayName");
                    return Some((TwEvent::Raid { viewers: num("msg-param-viewerCount") }, if n.is_empty() { name } else { n }));
                }
                // submysterygift — «подарил N подписок»: каждая придёт отдельным subgift, не считаем дважды
                _ => return None,
            };
            Some((ev, name))
        }
        "PRIVMSG" => {
            let bits = num("bits");
            (bits > 0).then(|| (TwEvent::Bits { bits }, name))
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ чтение чата

fn set_status(core: &Shared, i: usize, ok: Option<bool>, err: &str, detail: &str) {
    let mut c = core.lock().unwrap();
    let s = &mut c.tw_status[i];
    s.ok = ok;
    s.error = err.to_string();
    s.detail = detail.to_string();
    s.last = now();
}

fn chat_session(core: &Shared, chan: &str) -> Result<(), String> {
    let addr = ("irc.chat.twitch.tv", 6697).to_socket_addrs().map_err(|e| format!("нет связи с Twitch: {e}"))?.next().ok_or("нет адреса Twitch")?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| format!("нет связи с Twitch: {e}"))?;
    tcp.set_read_timeout(Some(Duration::from_secs(2))).ok();
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?.connect("irc.chat.twitch.tv", tcp).map_err(|e| format!("TLS: {e}"))?;
    let mut rd = BufReader::new(tls);
    let nick = format!("justinfan{}", 10000 + (now() as u64 % 80000));
    write!(rd.get_mut(), "CAP REQ :twitch.tv/tags twitch.tv/commands\r\nNICK {nick}\r\nJOIN #{chan}\r\n").map_err(|e| e.to_string())?;
    rd.get_mut().flush().ok();

    let started = Instant::now();
    let mut joined = false;
    let mut last_rx = Instant::now();
    let mut line = String::new();
    loop {
        match rd.read_line(&mut line) {
            Ok(0) => return Err("Twitch закрыл соединение".into()),
            Ok(_) => {
                last_rx = Instant::now();
                let l = std::mem::take(&mut line);
                let l = l.trim_end();
                if l.starts_with("PING") {
                    let _ = write!(rd.get_mut(), "{}\r\n", l.replacen("PING", "PONG", 1));
                    let _ = rd.get_mut().flush();
                    continue;
                }
                if !joined && (l.contains(" ROOMSTATE ") || l.contains(" 366 ")) {
                    joined = true;
                    set_status(core, 0, Some(true), "", chan);
                    log(&format!("[Twitch] чат #{chan} подключён"));
                }
                if l.contains(" NOTICE ") && l.contains("msg_channel_suspended") {
                    return Err(format!("канал {chan} не найден или заблокирован"));
                }
                if let Some((ev, name)) = parse_irc(l) {
                    core.lock().unwrap().handle_twitch(&ev, &name, false);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                // недочитанная строка остаётся в `line` и дочитается в следующий раз
                let (en, cur) = {
                    let c = core.lock().unwrap();
                    (c.cfg.twitch.enabled, channel_login(&c.cfg.twitch.channel))
                };
                if !en || cur != chan {
                    return Ok(());
                }
                if !joined && started.elapsed() > Duration::from_secs(15) {
                    return Err(format!("не удалось зайти в чат канала «{chan}» — проверь логин канала"));
                }
                if last_rx.elapsed() > Duration::from_secs(360) {
                    return Err("чат молчит слишком долго, переподключаюсь".into());
                }
            }
            Err(e) => return Err(format!("обрыв связи с чатом: {e}")),
        }
    }
}

fn channel_login(raw: &str) -> String {
    let s = raw.trim().trim_end_matches('/');
    let s = s.rsplit('/').next().unwrap_or(s);
    s.trim_start_matches('#').trim_start_matches('@').to_lowercase()
}

pub fn start(core: Shared) {
    let c1 = core.clone();
    thread::spawn(move || loop {
        let (en, chan) = {
            let c = c1.lock().unwrap();
            (c.cfg.twitch.enabled, channel_login(&c.cfg.twitch.channel))
        };
        if !en || chan.is_empty() {
            c1.lock().unwrap().tw_status[0] = SvcStatus::default();
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        set_status(&c1, 0, None, "", &chan);
        if let Err(e) = chat_session(&c1, &chan) {
            log(&format!("[Twitch] чат: {e}"));
            set_status(&c1, 0, Some(false), &e, &chan);
            thread::sleep(Duration::from_secs(5));
        }
    });
    thread::spawn(move || eventsub_loop(core));
}

// ------------------------------------------------------------------ EventSub (фолловеры, баллы)

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new().timeout(Duration::from_secs(15));
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

fn helix_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(401, _) => "вход в Twitch устарел — нажми «Войти через Twitch» ещё раз".into(),
        ureq::Error::Status(403, r) => format!("нет прав ({}) — войди через Twitch ещё раз", r.into_string().unwrap_or_default().chars().take(150).collect::<String>()),
        ureq::Error::Status(c, r) => format!("Twitch HTTP {c}: {}", r.into_string().unwrap_or_default().chars().take(150).collect::<String>()),
        ureq::Error::Transport(t) => format!("нет связи с Twitch: {t}"),
    }
}

#[derive(Clone, PartialEq)]
struct EsWant {
    token: String,
    client_id: String,
    channel: String,
    follow: bool,
    points: bool,
}

fn es_want(core: &Shared) -> Option<EsWant> {
    let c = core.lock().unwrap();
    let t = &c.cfg.twitch;
    let w = EsWant {
        token: t.token.trim().to_string(),
        client_id: t.client_id.trim().to_string(),
        channel: channel_login(&t.channel),
        follow: t.follow.on,
        points: t.points.on,
    };
    (t.enabled && !w.token.is_empty() && !w.client_id.is_empty() && (w.follow || w.points)).then_some(w)
}

fn eventsub_loop(core: Shared) {
    loop {
        core.lock().unwrap().tw_poke = false;
        let Some(w) = es_want(&core) else {
            core.lock().unwrap().tw_status[1] = SvcStatus::default();
            thread::sleep(Duration::from_secs(1));
            continue;
        };
        set_status(&core, 1, None, "", "");
        if let Err(e) = eventsub_session(&core, &w) {
            log(&format!("[Twitch] EventSub: {e}"));
            set_status(&core, 1, Some(false), &e, "");
            // при ошибке входа не долбим Twitch — ждём, пока поменяют настройки
            let until = Instant::now() + Duration::from_secs(if e.contains("войди") { 3600 } else { 10 });
            while Instant::now() < until {
                thread::sleep(Duration::from_secs(1));
                if std::mem::take(&mut core.lock().unwrap().tw_poke) || es_want(&core).as_ref() != Some(&w) {
                    break;
                }
            }
        }
    }
}

fn eventsub_session(core: &Shared, w: &EsWant) -> Result<(), String> {
    let agent = agent();
    let me: Value = agent
        .get("https://api.twitch.tv/helix/users")
        .set("Authorization", &format!("Bearer {}", w.token))
        .set("Client-Id", &w.client_id)
        .call()
        .map_err(helix_err)?
        .into_json()
        .map_err(|e| e.to_string())?;
    let uid = me["data"][0]["id"].as_str().ok_or("Twitch не вернул аккаунт")?.to_string();
    let login = me["data"][0]["login"].as_str().unwrap_or_default().to_string();
    if !w.channel.is_empty() && w.channel != login {
        return Err(format!("для фолловеров и баллов войди аккаунтом канала {} (сейчас вход: {login})", w.channel));
    }

    let (mut ws, _) = tungstenite::connect("wss://eventsub.wss.twitch.tv/ws").map_err(|e| format!("нет связи с EventSub: {e}"))?;
    if let tungstenite::stream::MaybeTlsStream::NativeTls(s) = ws.get_ref() {
        s.get_ref().set_read_timeout(Some(Duration::from_secs(2))).ok();
    }
    let mut last_rx = Instant::now();
    let mut keepalive = 30u64;
    let mut seen: Vec<String> = vec![];
    loop {
        match ws.read() {
            Ok(tungstenite::Message::Text(t)) => {
                last_rx = Instant::now();
                let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                let mtype = v["metadata"]["message_type"].as_str().unwrap_or_default();
                match mtype {
                    "session_welcome" => {
                        let session = v["payload"]["session"]["id"].as_str().unwrap_or_default().to_string();
                        keepalive = v["payload"]["session"]["keepalive_timeout_seconds"].as_u64().unwrap_or(10);
                        let mut subs = vec![];
                        if w.follow {
                            subs.push(("channel.follow", "2", json!({"broadcaster_user_id": uid, "moderator_user_id": uid})));
                        }
                        if w.points {
                            subs.push(("channel.channel_points_custom_reward_redemption.add", "1", json!({"broadcaster_user_id": uid})));
                        }
                        for (typ, ver, cond) in subs {
                            agent
                                .post("https://api.twitch.tv/helix/eventsub/subscriptions")
                                .set("Authorization", &format!("Bearer {}", w.token))
                                .set("Client-Id", &w.client_id)
                                .send_json(json!({"type": typ, "version": ver, "condition": cond, "transport": {"method": "websocket", "session_id": session}}))
                                .map_err(helix_err)?;
                        }
                        set_status(core, 1, Some(true), "", &login);
                        log(&format!("[Twitch] EventSub подключён ({login})"));
                    }
                    "notification" => {
                        let id = v["metadata"]["message_id"].as_str().unwrap_or_default().to_string();
                        if seen.contains(&id) {
                            continue;
                        }
                        seen.push(id);
                        if seen.len() > 100 {
                            seen.remove(0);
                        }
                        let ev = &v["payload"]["event"];
                        let name = ev["user_name"].as_str().or(ev["user_login"].as_str()).unwrap_or("Аноним").to_string();
                        let e = match v["payload"]["subscription"]["type"].as_str().unwrap_or_default() {
                            "channel.follow" => Some(TwEvent::Follow),
                            "channel.channel_points_custom_reward_redemption.add" => Some(TwEvent::Points {
                                reward: ev["reward"]["title"].as_str().unwrap_or_default().to_string(),
                                cost: ev["reward"]["cost"].as_u64().unwrap_or(0),
                            }),
                            _ => None,
                        };
                        if let Some(e) = e {
                            core.lock().unwrap().handle_twitch(&e, &name, false);
                        }
                    }
                    "session_reconnect" | "revocation" => return Ok(()), // переподключимся заново
                    _ => {} // session_keepalive
                }
            }
            Ok(tungstenite::Message::Close(_)) => return Err("EventSub закрыл соединение".into()),
            Ok(_) => last_rx = Instant::now(),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if std::mem::take(&mut core.lock().unwrap().tw_poke) || es_want(core).as_ref() != Some(w) {
                    let _ = ws.close(None);
                    return Ok(());
                }
                if last_rx.elapsed() > Duration::from_secs(keepalive + 15) {
                    return Err("нет связи с EventSub, переподключаюсь".into());
                }
            }
            Err(e) => return Err(format!("EventSub: {e}")),
        }
    }
}

// ------------------------------------------------------------------ вход через Twitch (implicit grant)

pub fn redirect(port: u16) -> String {
    format!("http://localhost:{port}/twitch")
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn auth_url(client_id: &str, port: u16, state: &str) -> String {
    format!(
        "https://id.twitch.tv/oauth2/authorize?client_id={}&redirect_uri={}&response_type=token&scope={}&state={}&force_verify=true",
        enc(client_id.trim()),
        enc(&redirect(port)),
        enc(SCOPES),
        enc(state)
    )
}

/// Twitch отдаёт токен после «#» — его видит только страница, поэтому она пересылает его программе
pub fn callback_page() -> String {
    r#"<!doctype html><meta charset=utf-8><title>Donathon Timer</title>
<body style="font-family:Segoe UI,sans-serif;background:#16171d;color:#eee;display:grid;place-items:center;height:90vh">
<div id=m style="text-align:center"><h2>Подключаю Twitch…</h2></div>
<script>
const q = location.hash.length > 1 ? location.hash.slice(1) : location.search.slice(1);
fetch('/api/twitch_token?' + q).then(r => r.text()).then(t => document.getElementById('m').innerHTML = t)
  .catch(() => document.getElementById('m').innerHTML = '<h2>Программа не отвечает — она запущена?</h2>');
</script>"#
        .to_string()
}

pub fn token_callback(core: &Shared, query: &str) -> String {
    let p = |k: &str| crate::net::qparam(query, k);
    let done = |ok: bool, t: &str| format!("<div style=\"font-size:64px\">{}</div><h2>{t}</h2><p style=\"color:#999\">Эту вкладку можно закрыть.</p>", if ok { "✅" } else { "⚠️" });
    if let Some(e) = p("error_description").or_else(|| p("error")) {
        return done(false, &format!("Twitch: {e}"));
    }
    let (Some(token), Some(state)) = (p("access_token"), p("state")) else {
        return done(false, "Нет токена — попробуй войти ещё раз из программы.");
    };
    {
        let c = core.lock().unwrap();
        if c.tw_state.is_empty() || c.tw_state != state {
            return done(false, "Ссылка устарела — нажми «Войти через Twitch» в программе ещё раз.");
        }
    }
    let v: Value = match agent().get("https://id.twitch.tv/oauth2/validate").set("Authorization", &format!("OAuth {token}")).call() {
        Ok(r) => r.into_json().unwrap_or(Value::Null),
        Err(e) => return done(false, &format!("Twitch не подтвердил вход: {}", helix_err(e))),
    };
    let login = v["login"].as_str().unwrap_or_default().to_string();
    let mut c = core.lock().unwrap();
    let t = &mut c.cfg.twitch;
    t.token = token;
    t.token_login = login.clone();
    t.token_expires = now() + v["expires_in"].as_f64().unwrap_or(0.0);
    if t.channel.trim().is_empty() {
        t.channel = login.clone();
    }
    t.enabled = true;
    c.tw_state.clear();
    c.tw_poke = true;
    c.save_config();
    log(&format!("[Twitch] вход выполнен: {login}"));
    done(true, &format!("Twitch подключён: {login}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chat_events() {
        let sub = r"@badge-info=;display-name=Vasya;login=vasya;msg-id=resub;msg-param-cumulative-months=5;msg-param-sub-plan=1000 :tmi.twitch.tv USERNOTICE #chan :hi";
        assert_eq!(parse_irc(sub), Some((TwEvent::PaidSub { tier: "1000".into(), months: 5 }, "Vasya".into())));
        let prime = r"@display-name=Petya;msg-id=sub;msg-param-sub-plan=Prime :tmi.twitch.tv USERNOTICE #chan";
        assert_eq!(parse_irc(prime), Some((TwEvent::Prime { months: 1 }, "Petya".into())));
        let gift = r"@display-name=Santa;msg-id=subgift;msg-param-recipient-display-name=Kid :tmi.twitch.tv USERNOTICE #chan";
        assert_eq!(parse_irc(gift), Some((TwEvent::Gift { to: "Kid".into() }, "Santa".into())));
        let mystery = r"@display-name=Santa;msg-id=submysterygift;msg-param-mass-gift-count=5 :tmi.twitch.tv USERNOTICE #chan";
        assert_eq!(parse_irc(mystery), None);
        let up = r"@display-name=Kid;msg-id=giftpaidupgrade :tmi.twitch.tv USERNOTICE #chan";
        assert_eq!(parse_irc(up), Some((TwEvent::GiftUpgrade, "Kid".into())));
        let raid = r"@display-name=Raider;msg-id=raid;msg-param-displayName=Big\sRaider;msg-param-viewerCount=42 :tmi.twitch.tv USERNOTICE #chan";
        assert_eq!(parse_irc(raid), Some((TwEvent::Raid { viewers: 42 }, "Big Raider".into())));
        let bits = r"@bits=250;display-name=Rich :rich!rich@rich.tmi.twitch.tv PRIVMSG #chan :Cheer250 go";
        assert_eq!(parse_irc(bits), Some((TwEvent::Bits { bits: 250 }, "Rich".into())));
        let plain = r"@display-name=A :a!a@a.tmi.twitch.tv PRIVMSG #chan :hello";
        assert_eq!(parse_irc(plain), None);
        assert_eq!(parse_irc("PING :tmi.twitch.tv"), None);
    }

    #[test]
    fn channel_from_link() {
        assert_eq!(channel_login("https://www.twitch.tv/SomeStreamer/"), "somestreamer");
        assert_eq!(channel_login("#chan"), "chan");
        assert_eq!(channel_login("  Chan "), "chan");
    }
}
