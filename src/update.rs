//! Автообновление через релизы GitHub.
//! Берём последний релиз, сравниваем версию, качаем DonathonTimer.exe рядом,
//! подменяем свой exe (запущенный exe в Windows можно переименовать) и перезапускаемся.

use crate::core::{base_dir, log, Shared};
use serde_json::Value;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const REPO: &str = "Zairez1/donathon-timer";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const ASSET: &str = "DonathonTimer.exe";

#[derive(Clone, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available { version: String, url: String, notes: String },
    Downloading { version: String, done: u64, total: u64 },
    Failed(String),
}

pub type UpdState = Arc<Mutex<Status>>;

pub fn new_state() -> UpdState {
    Arc::new(Mutex::new(Status::Idle))
}

fn api_url() -> String {
    // для тестов можно подставить свой адрес
    std::env::var("DONATHON_UPDATE_API").unwrap_or_else(|_| format!("https://api.github.com/repos/{REPO}/releases/latest"))
}

pub fn releases_page() -> String {
    format!("https://github.com/{REPO}/releases")
}

fn agent() -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .user_agent(&format!("DonathonTimer/{VERSION}"));
    if let Ok(tls) = native_tls::TlsConnector::new() {
        b = b.tls_connector(Arc::new(tls));
    }
    b.build()
}

/// "v2.1.0" -> [2,1,0]
fn parse_ver(s: &str) -> Vec<u64> {
    s.trim().trim_start_matches(['v', 'V']).split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    let (mut r, mut l) = (parse_ver(remote), parse_ver(local));
    let n = r.len().max(l.len());
    r.resize(n, 0);
    l.resize(n, 0);
    !r.is_empty() && r > l
}

fn fetch_latest() -> Result<Option<(String, String, String)>, String> {
    let resp = agent()
        .get(&api_url())
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "релизов на GitHub пока нет".to_string(),
            ureq::Error::Status(403, _) | ureq::Error::Status(429, _) => "GitHub временно ограничил запросы, попробую позже".to_string(),
            ureq::Error::Status(c, _) => format!("GitHub ответил HTTP {c}"),
            ureq::Error::Transport(_) => "нет связи с GitHub".to_string(),
        })?;
    let v: Value = resp.into_json().map_err(|e| format!("непонятный ответ GitHub: {e}"))?;
    let tag = v["tag_name"].as_str().unwrap_or_default().to_string();
    if !is_newer(&tag, VERSION) {
        return Ok(None);
    }
    let url = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str() == Some(ASSET))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| format!("в релизе {tag} нет файла {ASSET}"))?
        .to_string();
    let notes: String = v["body"].as_str().unwrap_or_default().chars().take(600).collect();
    Ok(Some((tag.trim_start_matches(['v', 'V']).to_string(), url, notes)))
}

/// Проверка в фоне. `quiet` — при автоматической проверке ошибки сети не показываем.
pub fn check(state: &UpdState, quiet: bool, ctx: eframe::egui::Context) {
    {
        let mut s = state.lock().unwrap();
        if matches!(*s, Status::Checking | Status::Downloading { .. }) {
            return;
        }
        *s = Status::Checking;
    }
    let state = state.clone();
    std::thread::spawn(move || {
        let r = fetch_latest();
        let mut s = state.lock().unwrap();
        *s = match r {
            Ok(Some((version, url, notes))) => {
                log(&format!("Доступно обновление {version}"));
                Status::Available { version, url, notes }
            }
            Ok(None) => Status::UpToDate,
            Err(e) if quiet => {
                log(&format!("Проверка обновлений: {e}"));
                Status::Idle
            }
            Err(e) => Status::Failed(e),
        };
        ctx.request_repaint();
    });
}

/// Скачать и поставить. При успехе программа перезапускается сама.
pub fn install(state: &UpdState, core: Shared, ctx: eframe::egui::Context) {
    let (version, url) = match &*state.lock().unwrap() {
        Status::Available { version, url, .. } => (version.clone(), url.clone()),
        _ => return,
    };
    *state.lock().unwrap() = Status::Downloading { version: version.clone(), done: 0, total: 0 };
    let state = state.clone();
    std::thread::spawn(move || {
        if let Err(e) = download_and_swap(&state, &version, &url, &ctx) {
            log(&format!("Обновление не удалось: {e}"));
            *state.lock().unwrap() = Status::Failed(e);
            ctx.request_repaint();
            return;
        }
        log(&format!("Обновлено до {version}, перезапуск"));
        core.lock().unwrap().save_state();
        let exe = std::env::current_exe().unwrap_or_else(|_| base_dir().join(ASSET));
        let _ = std::process::Command::new(exe).arg("--after-update").spawn();
        std::process::exit(0);
    });
}

fn download_and_swap(state: &UpdState, version: &str, url: &str, ctx: &eframe::egui::Context) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("нет папки программы")?.to_path_buf();
    let new_path = dir.join("DonathonTimer.new.exe");
    let old_path = dir.join("DonathonTimer.old.exe");

    let resp = agent().get(url).call().map_err(|e| format!("не скачалось: {e}"))?;
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut data = Vec::with_capacity(total as usize);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("обрыв загрузки: {e}"))?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        *state.lock().unwrap() = Status::Downloading { version: version.into(), done: data.len() as u64, total };
        ctx.request_repaint();
    }
    if (total > 0 && data.len() as u64 != total) || data.len() < 500_000 || !data.starts_with(b"MZ") {
        return Err("скачанный файл повреждён".into());
    }
    std::fs::write(&new_path, &data).map_err(|e| format!("не удалось записать файл: {e}"))?;
    let _ = std::fs::remove_file(&old_path);
    std::fs::rename(&exe, &old_path).map_err(|e| format!("не удалось заменить exe: {e}"))?;
    if let Err(e) = std::fs::rename(&new_path, &exe) {
        let _ = std::fs::rename(&old_path, &exe); // вернуть как было
        return Err(format!("не удалось заменить exe: {e}"));
    }
    Ok(())
}

/// Убрать остаток прошлого обновления (старая копия может ещё пару секунд держать файл)
pub fn cleanup() {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) else { return };
    std::thread::spawn(move || {
        for _ in 0..20 {
            let mut left = false;
            for name in ["DonathonTimer.old.exe", "DonathonTimer.new.exe"] {
                let p = dir.join(name);
                if p.exists() && std::fs::remove_file(&p).is_err() {
                    left = true;
                }
            }
            if !left {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::is_newer;
    #[test]
    fn versions() {
        assert!(is_newer("v2.1.0", "2.0.0"));
        assert!(is_newer("2.0.1", "2.0.0"));
        assert!(is_newer("v10.0", "9.9.9"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("2.0", "2.0.0"));
        assert!(!is_newer("v1.9.9", "2.0.0"));
        assert!(!is_newer("garbage", "2.0.0"));
    }
}
