//! Локализация интерфейса: строки RU/EN и синхронизация со Slint-синглтоном.
//!
//! Словарь повторяет `copy` из legacy `src/main.jsx`: ключи стабильны, тексты
//! можно править независимо от разметки. Slint получает уже переведённое
//! значение через сеттер `Strings`, поэтому `.slint` ничего не знает о языках.

/// Язык интерфейса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Ru,
    En,
}

impl Locale {
    pub fn code(self) -> &'static str {
        match self {
            Self::Ru => "ru",
            Self::En => "en",
        }
    }

    /// Выбор языка: сохранённое значение важнее системной локали.
    pub fn resolve(saved: Option<&str>, system_hint: Option<&str>) -> Self {
        match saved.map(str::trim) {
            Some("ru") => Self::Ru,
            Some("en") => Self::En,
            _ => match system_hint.map(str::trim) {
                Some(hint) if hint_is_russian(hint) => Self::Ru,
                _ => Self::En,
            },
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Ru => Self::En,
            Self::En => Self::Ru,
        }
    }
}

fn hint_is_russian(hint: &str) -> bool {
    let lower = hint.to_lowercase();
    lower
        .split(['-', '_', ';', ',', '.'])
        .any(|part| matches!(part, "ru" | "be" | "uk" | "kz"))
}

/// Все подписи, которые показывает интерфейс.
pub struct Strings {
    pub nav_now: &'static str,
    pub nav_platforms: &'static str,
    pub nav_settings: &'static str,
    pub nav_about: &'static str,

    pub now_title: &'static str,
    pub nothing: &'static str,
    pub empty_hint: &'static str,
    pub unknown_artist: &'static str,
    pub no_album: &'static str,
    pub paused: &'static str,
    pub label_track: &'static str,
    pub label_video: &'static str,
    pub label_media: &'static str,
    pub label_development: &'static str,
    /// Метка live-трансляции на месте прогресс-бара.
    pub live: &'static str,
    pub hide_activity: &'static str,

    pub preview_title: &'static str,
    pub preview_rich: &'static str,
    pub listening_to: &'static str,
    pub watching: &'static str,
    pub listening_now: &'static str,
    pub watching_now: &'static str,
    pub listen: &'static str,
    pub watch: &'static str,
    pub share: &'static str,

    pub platforms_title: &'static str,
    pub platforms_hint: &'static str,
    pub group_music: &'static str,
    pub group_video: &'static str,
    pub group_streams: &'static str,
    pub group_development: &'static str,
    pub state_enabled: &'static str,
    pub state_disabled: &'static str,
    pub state_playing: &'static str,
    pub state_paused: &'static str,

    pub settings_title: &'static str,
    pub settings_hint: &'static str,
    pub update_title: &'static str,
    pub update_source: &'static str,
    pub update_not_configured: &'static str,
    pub check_updates: &'static str,
    pub checking: &'static str,
    pub installing: &'static str,
    pub current_version: &'static str,
    pub update_available: &'static str,
    pub update_unavailable: &'static str,
    pub update_later: &'static str,
    pub update_open: &'static str,
    pub close: &'static str,
    pub auto_updates: &'static str,
    pub auto_updates_hint: &'static str,
    pub beta_updates: &'static str,
    pub beta_updates_hint: &'static str,
    pub language: &'static str,
    pub russian: &'static str,
    pub english: &'static str,
    pub app_group: &'static str,
    pub tray: &'static str,
    pub tray_hint: &'static str,
    pub startup: &'static str,
    pub startup_hint: &'static str,
    pub startup_tray: &'static str,
    pub startup_tray_hint: &'static str,
    pub discord_group: &'static str,
    pub listen_button: &'static str,
    pub listen_hint: &'static str,
    pub watch_button: &'static str,
    pub watch_hint: &'static str,
    pub share_actify: &'static str,
    pub share_hint: &'static str,
    pub paused_track: &'static str,
    pub paused_hint: &'static str,
    pub blocked_title: &'static str,
    pub blocked_hint: &'static str,
    pub blocked_placeholder: &'static str,

    pub hide_question: &'static str,
    pub hide_question_hint: &'static str,
    pub cancel: &'static str,
    pub hide_track: &'static str,
    pub disable_browser: &'static str,
    pub exclude: &'static str,

    pub toast_enabled: &'static str,
    pub toast_disabled: &'static str,
    pub toast_save_error: &'static str,
    pub toast_hidden: &'static str,
    pub toast_update_started: &'static str,
    pub toast_update_failed: &'static str,

    pub discord_connected: &'static str,
    pub discord_unavailable: &'static str,
    pub presence_active: &'static str,
    pub waiting_discord: &'static str,

    pub about_title: &'static str,
    pub about_tagline: &'static str,
    pub about_fork_author: &'static str,
    pub about_original_author: &'static str,
    pub about_license: &'static str,
    pub about_attribution: &'static str,
    pub about_open_fork: &'static str,
    pub about_open_original: &'static str,
    pub about_open_license: &'static str,
    pub about_tech: &'static str,
}

pub const RU: Strings = Strings {
    nav_now: "Сейчас играет",
    nav_platforms: "Платформы",
    nav_settings: "Настройки",
    nav_about: "О программе",

    now_title: "Сейчас играет",
    nothing: "Сейчас ничего не играет",
    empty_hint: "Запустите трек или видео в поддерживаемом приложении или браузере — Actify подхватит его автоматически.",
    unknown_artist: "Неизвестный исполнитель",
    no_album: "Альбом не указан",
    paused: "На паузе",
    label_track: "ТРЕК",
    label_video: "ВИДЕО",
    label_media: "МЕДИА",
    label_development: "РАЗРАБОТКА",
    live: "LIVE",
    hide_activity: "Не показывать эту активность",

    preview_title: "Предпросмотр в Discord",
    preview_rich: "Rich Presence",
    listening_to: "Слушает",
    watching: "Смотрит",
    listening_now: "Сейчас слушает",
    watching_now: "Сейчас смотрит",
    listen: "Слушать",
    watch: "Смотреть",
    share: "Actify",

    platforms_title: "Платформы",
    platforms_hint: "Включайте только источники, которые должны публиковаться в Discord.",
    group_music: "МУЗЫКА",
    group_video: "ВИДЕО",
    group_streams: "ТРАНСЛЯЦИИ",
    group_development: "РАЗРАБОТКА",
    state_enabled: "Включена",
    state_disabled: "Выключена",
    state_playing: "Играет сейчас",
    state_paused: "На паузе",

    settings_title: "Настройки",
    settings_hint: "Настройки Actify и публикации медиа-активности.",
    update_title: "Обновления",
    update_source: "Проверка обновлений через GitHub",
    update_not_configured: "Источник обновлений ещё не настроен.",
    check_updates: "Проверить обновления",
    checking: "Проверяем…",
    installing: "Обновляем…",
    current_version: "Установлена актуальная версия",
    update_available: "Доступна версия",
    update_unavailable: "Не удалось проверить обновления",
    update_later: "Позже",
    update_open: "Скачать",
    close: "Закрыть",
    auto_updates: "Проверять обновления автоматически",
    auto_updates_hint: "Проверять новую версию при запуске Actify.",
    beta_updates: "Получать beta-версии",
    beta_updates_hint: "Стабильные версии также будут предлагаться.",
    language: "Язык интерфейса",
    russian: "Русский",
    english: "English",
    app_group: "ПРИЛОЖЕНИЕ",
    tray: "Оставлять в трее при закрытии",
    tray_hint: "Синхронизация с Discord продолжает работать после закрытия окна.",
    startup: "Запускать вместе с Windows",
    startup_hint: "Запускать Actify автоматически после входа в Windows.",
    startup_tray: "Запускать в трее",
    startup_tray_hint: "Запускать Actify в фоне без открытия окна. Работает вместе с автозапуском.",
    discord_group: "ИНТЕГРАЦИЯ С DISCORD",
    listen_button: "Кнопка «Слушать»",
    listen_hint: "Показывать ссылку на трек в Discord и предпросмотре.",
    watch_button: "Кнопка «Смотреть»",
    watch_hint: "Показывать ссылку на видео YouTube в Discord и предпросмотре.",
    share_actify: "Делиться Actify",
    share_hint: "Показывать дополнительную кнопку Actify в активности Discord.",
    paused_track: "Показывать трек на паузе",
    paused_hint: "Если выключено, активность исчезает из Discord при паузе.",
    blocked_title: "Исключения сайтов",
    blocked_hint: "Добавьте домены, активность с которых не нужно публиковать в Discord.",
    blocked_placeholder: "например, example.com",

    hide_question: "Не показывать активность?",
    hide_question_hint: "Actify перестанет публиковать текущую активность в Discord.",
    cancel: "Отмена",
    hide_track: "Скрыть этот трек",
    disable_browser: "Отключить браузер",
    exclude: "Исключить",

    toast_enabled: "Настройка включена",
    toast_disabled: "Настройка выключена",
    toast_save_error: "Не удалось изменить настройку",
    toast_hidden: "Активность больше не публикуется",
    toast_update_started: "Обновление скачано — Actify-rs перезапустится",
    toast_update_failed: "Не удалось установить обновление",

    discord_connected: "Discord подключён",
    discord_unavailable: "Discord недоступен",
    presence_active: "Rich Presence активен",
    waiting_discord: "Ожидание Discord",

    about_title: "О программе",
    about_tagline: "Нативная переработка Actify на Rust",
    about_fork_author: "Автор переработки: peshk0v",
    about_original_author: "Оригинальный Actify: goshkow",
    about_license: "Лицензия MIT",
    about_attribution: "Actify-rs is a Rust rework of Actify by goshkow, distributed under the MIT License.",
    about_open_fork: "Репозиторий Actify-rs",
    about_open_original: "Оригинальный Actify",
    about_open_license: "Текст лицензии MIT",
    about_tech: "Slint UI · Rust · без Electron, Node.js и .NET",
};

pub const EN: Strings = Strings {
    nav_now: "Now playing",
    nav_platforms: "Platforms",
    nav_settings: "Settings",
    nav_about: "About",

    now_title: "Now playing",
    nothing: "Nothing is playing",
    empty_hint: "Start a track or video in a supported app or browser — Actify will detect it automatically.",
    unknown_artist: "Unknown artist",
    no_album: "No album specified",
    paused: "Paused",
    label_track: "TRACK",
    label_video: "VIDEO",
    label_media: "MEDIA",
    label_development: "DEVELOPMENT",
    live: "LIVE",
    hide_activity: "Hide this activity",

    preview_title: "Discord preview",
    preview_rich: "Rich Presence",
    listening_to: "Listening to",
    watching: "Watching",
    listening_now: "Listening now",
    watching_now: "Watching now",
    listen: "Listen",
    watch: "Watch",
    share: "Actify",

    platforms_title: "Platforms",
    platforms_hint: "Enable only the sources that should be published to Discord.",
    group_music: "MUSIC",
    group_video: "VIDEO",
    group_streams: "STREAMS",
    group_development: "DEVELOPMENT",
    state_enabled: "Enabled",
    state_disabled: "Disabled",
    state_playing: "Playing now",
    state_paused: "Paused",

    settings_title: "Settings",
    settings_hint: "Actify and media activity settings.",
    update_title: "Updates",
    update_source: "Update checks through GitHub",
    update_not_configured: "The update source is not configured yet.",
    check_updates: "Check for updates",
    checking: "Checking…",
    installing: "Updating…",
    current_version: "You are up to date",
    update_available: "Version available",
    update_unavailable: "Could not check for updates",
    update_later: "Later",
    update_open: "Download",
    close: "Close",
    auto_updates: "Check for updates automatically",
    auto_updates_hint: "Check for a new version when Actify starts.",
    beta_updates: "Include beta versions",
    beta_updates_hint: "Stable versions will still be offered.",
    language: "Interface language",
    russian: "Русский",
    english: "English",
    app_group: "APPLICATION",
    tray: "Keep running in the tray",
    tray_hint: "Discord synchronization continues after the window is closed.",
    startup: "Launch with Windows",
    startup_hint: "Start Actify automatically after signing in to Windows.",
    startup_tray: "Start in the tray",
    startup_tray_hint: "Start Actify in the background without opening the window. Works with Windows startup.",
    discord_group: "DISCORD INTEGRATION",
    listen_button: "Listen button",
    listen_hint: "Show the track link in Discord and the preview.",
    watch_button: "Watch button",
    watch_hint: "Show the YouTube video link in Discord and the preview.",
    share_actify: "Share Actify",
    share_hint: "Show an additional Actify button in Discord activity.",
    paused_track: "Show paused tracks",
    paused_hint: "When disabled, activity disappears from Discord when playback is paused.",
    blocked_title: "Blocked websites",
    blocked_hint: "Add domains whose activity should never be published to Discord.",
    blocked_placeholder: "for example, example.com",

    hide_question: "Hide this activity?",
    hide_question_hint: "Actify will stop publishing the current activity to Discord.",
    cancel: "Cancel",
    hide_track: "Hide this track",
    disable_browser: "Disable browser",
    exclude: "Exclude",

    toast_enabled: "Setting enabled",
    toast_disabled: "Setting disabled",
    toast_save_error: "Could not change the setting",
    toast_hidden: "The activity is no longer published",
    toast_update_started: "Update downloaded — Actify-rs will restart",
    toast_update_failed: "Could not install the update",

    discord_connected: "Discord connected",
    discord_unavailable: "Discord unavailable",
    presence_active: "Rich Presence active",
    waiting_discord: "Waiting for Discord",

    about_title: "About",
    about_tagline: "Native Rust rework of Actify",
    about_fork_author: "Fork author: peshk0v",
    about_original_author: "Original Actify: goshkow",
    about_license: "MIT License",
    about_attribution: "Actify-rs is a Rust rework of Actify by goshkow, distributed under the MIT License.",
    about_open_fork: "Actify-rs repository",
    about_open_original: "Original Actify",
    about_open_license: "MIT License text",
    about_tech: "Slint UI · Rust · no Electron, Node.js or .NET",
};

pub fn strings(locale: Locale) -> &'static Strings {
    match locale {
        Locale::Ru => &RU,
        Locale::En => &EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_language_wins_over_system_hint() {
        assert_eq!(Locale::resolve(Some("en"), Some("ru-RU")), Locale::En);
        assert_eq!(Locale::resolve(Some("ru"), Some("en-US")), Locale::Ru);
    }

    #[test]
    fn system_hint_picks_russian_when_saved_language_is_absent() {
        assert_eq!(Locale::resolve(None, Some("ru-RU")), Locale::Ru);
        assert_eq!(Locale::resolve(Some("unknown"), Some("be-BY")), Locale::Ru);
        assert_eq!(Locale::resolve(None, Some("en-US")), Locale::En);
        assert_eq!(Locale::resolve(None, None), Locale::En);
    }

    #[test]
    fn both_dictionaries_are_complete_and_attribution_is_kept() {
        for table in [&RU, &EN] {
            assert!(!table.nothing.is_empty());
            assert!(table.about_attribution.contains("goshkow"));
            assert!(table.about_attribution.contains("MIT"));
            assert!(table.about_fork_author.contains("peshk0v"));
        }
        assert_eq!(strings(Locale::Ru).nav_now, "Сейчас играет");
        assert_eq!(strings(Locale::En).nav_now, "Now playing");
        assert_eq!(strings(Locale::Ru).live, "LIVE");
        assert_eq!(strings(Locale::En).live, "LIVE");
        assert_eq!(Locale::Ru.other(), Locale::En);
        assert_eq!(Locale::En.code(), "en");
    }

    #[test]
    fn russian_texts_are_utf8_and_not_double_encoded() {
        for table in [&RU, &EN] {
            for value in [
                table.nav_now,
                table.paused,
                table.unknown_artist,
                table.group_music,
                table.listen_button,
            ] {
                assert!(!value.contains('\u{0420}'), "{value} looks double encoded");
            }
        }
        assert_eq!(RU.paused, "На паузе");
        assert_eq!(RU.group_streams, "ТРАНСЛЯЦИИ");
    }
}
