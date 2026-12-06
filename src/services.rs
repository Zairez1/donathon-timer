//! Список сервисов донатов: название, значок, подсказки. Порядок = индексы в Core::status.

pub struct SvcInfo {
    /// ключ в config.json
    pub key: &'static str,
    pub name: &'static str,
    /// буквы на значке и его цвет
    pub badge: &'static str,
    pub color: [u8; 3],
    pub badge_text: [u8; 3],
    pub site: &'static str,
    /// как часто спрашивать сервис, сек
    pub interval: f64,
    pub token_label: &'static str,
    pub help: &'static str,
    /// официальный значок сервиса (png с его сайта)
    pub icon: &'static [u8],
}

pub const DONATEPAY: usize = 0;
pub const DONATELLO: usize = 1;
pub const DONATIONALERTS: usize = 2;
pub const STREAMELEMENTS: usize = 3;
pub const MONOBANK: usize = 4;
pub const COUNT: usize = 5;

pub const SERVICES: [SvcInfo; COUNT] = [
    SvcInfo {
        key: "donatepay",
        name: "DonatePay",
        badge: "DP",
        color: [46, 160, 255],
        badge_text: [255, 255, 255],
        site: "https://donatepay.ru",
        interval: 20.0,
        token_label: "API-ключ DonatePay",
        help: "Ключ: donatepay.ru → Настройки → API. Валюта — ₽. Проверка раз в 20 сек (лимит DonatePay).",
        icon: include_bytes!("../assets/icons/donatepay.png"),
    },
    SvcInfo {
        key: "donatello",
        name: "Donatello",
        badge: "D",
        color: [255, 196, 0],
        badge_text: [30, 30, 30],
        site: "https://donatello.to",
        interval: 10.0,
        token_label: "API-токен Donatello",
        help: "Токен: donatello.to → Панель → Інтеграції / API. Обычно ₴. Проверка раз в 10 сек.",
        icon: include_bytes!("../assets/icons/donatello.png"),
    },
    SvcInfo {
        key: "donationalerts",
        name: "DonationAlerts",
        badge: "DA",
        color: [245, 124, 0],
        badge_text: [255, 255, 255],
        site: "https://www.donationalerts.com",
        interval: 10.0,
        token_label: "",
        help: "Подключение через вход в аккаунт DonationAlerts (один раз). Проверка раз в 10 сек.",
        icon: include_bytes!("../assets/icons/donationalerts.png"),
    },
    SvcInfo {
        key: "streamelements",
        name: "StreamElements",
        badge: "SE",
        color: [124, 77, 255],
        badge_text: [255, 255, 255],
        site: "https://streamelements.com",
        interval: 10.0,
        token_label: "JWT-токен StreamElements",
        help: "Токен: streamelements.com → значок профиля → Account → Channels → Show secrets → JWT Token. Обычно $ или €. Проверка раз в 10 сек.",
        icon: include_bytes!("../assets/icons/streamelements.png"),
    },
    SvcInfo {
        key: "monobank",
        name: "Monobank (банка)",
        badge: "mono",
        color: [20, 20, 22],
        badge_text: [255, 255, 255],
        site: "https://api.monobank.ua",
        interval: 61.0,
        token_label: "Токен Monobank API",
        help: "Токен: api.monobank.ua → войти через приложение → «Активувати». Засчитываются пополнения банки, ₴. Monobank разрешает проверку раз в минуту — донат появится с задержкой до 1 минуты.",
        icon: include_bytes!("../assets/icons/monobank.png"),
    },
];

pub const TWITCH: SvcInfo = SvcInfo {
    key: "twitch",
    name: "Twitch",
    badge: "TW",
    color: [145, 70, 255],
    badge_text: [255, 255, 255],
    site: "https://www.twitch.tv",
    interval: 0.0,
    token_label: "",
    help: "",
    icon: include_bytes!("../assets/icons/twitch.png"),
};

/// Найти сервис по названию из списка донатов (для значка)
pub fn by_name(name: &str) -> Option<&'static SvcInfo> {
    if name == TWITCH.name {
        return Some(&TWITCH);
    }
    SERVICES.iter().find(|s| s.name == name || s.key == name.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_valid_png() {
        for s in SERVICES.iter().chain(std::iter::once(&TWITCH)) {
            let img = image::load_from_memory(s.icon).unwrap_or_else(|e| panic!("значок {}: {e}", s.key));
            assert!(img.width() >= 64, "значок {} слишком маленький", s.key);
        }
    }
}