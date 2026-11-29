//! Определение платформы по источнику (`SourceAppUserModelId`) и заголовку окна.
//!
//! Порядок повторяет `PlatformFromSource` из legacy media bridge:
//!
//! 1. URL в заголовке — абсолютный приоритет (Kick URL важнее слова Twitch в
//!    заголовке страницы).
//! 2. URL есть, но хост не поддержан → «Браузер» для браузерного источника.
//! 3. Desktop AUMID/процесс плеера до любых текстовых маркеров.
//! 4. Текстовые маркеры в `source + " " + windowTitle`.
//! 5. Иначе источник неподдерживаемый (`None` — legacy «Медиаплеер», такие
//!    треки отбрасываются).
//!
//! Legacy содержит двойную перекодировку UTF-8 (`Р‘СЂР°СѓР·РµСЂ`, `РЇРЅРґРµРєСЃ
//! РњСѓР·С‹РєР°`, `РЎР±РµСЂ Р—РІСѓРє`). Здесь используются корректные литералы, а
//! тесты [`tests`](self) фиксируют это поведение.

use std::borrow::Cow;
use std::sync::OnceLock;

use regex::Regex;
use url::Url;

use crate::platform::{Platform, is_browser_source};

/// `source + " " + windowTitle` без аллокации, когда заголовка нет
/// (типичный случай SMTC-поллинга).
fn text_value<'a>(source: &'a str, window_title: &'a str) -> Cow<'a, str> {
    if window_title.trim().is_empty() {
        Cow::Borrowed(source)
    } else {
        Cow::Owned(format!("{source} {window_title}"))
    }
}

fn url_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?i)https?://[^\s]+").expect("static URL regex"))
}

fn bare_host_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)^(?:www\.)?[a-z0-9-]+(?:\.[a-z0-9-]+)+(?::\d+)?(?:[/?#]|$)")
            .expect("static bare host regex")
    })
}

fn domain_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)(?:https?://)?(?:www\.)?([a-z0-9-]+(?:\.[a-z0-9-]+)+)").expect("static domain regex")
    })
}

fn word_pattern(word: &'static str) -> &'static Regex {
    static SOUNDCLOUD: OnceLock<Regex> = OnceLock::new();
    static SPOTIFY: OnceLock<Regex> = OnceLock::new();
    static DEEZER: OnceLock<Regex> = OnceLock::new();
    static TIDAL: OnceLock<Regex> = OnceLock::new();
    static TWITCH: OnceLock<Regex> = OnceLock::new();
    static RUTUBE: OnceLock<Regex> = OnceLock::new();
    static NETFLIX: OnceLock<Regex> = OnceLock::new();
    static KINOPOISK: OnceLock<Regex> = OnceLock::new();
    let slot = match word {
        "soundcloud" => &SOUNDCLOUD,
        "spotify" => &SPOTIFY,
        "deezer" => &DEEZER,
        "tidal" => &TIDAL,
        "twitch" => &TWITCH,
        "rutube" => &RUTUBE,
        "netflix" => &NETFLIX,
        "kinopoisk" => &KINOPOISK,
        _ => unreachable!("only known marker words have regexes"),
    };
    slot.get_or_init(|| Regex::new(&format!(r"(?i)\b{word}\b")).expect("static marker regex"))
}

/// Извлекает первый `http(s)` URL из строки и обрезает висящие скобки и кавычки.
pub fn extract_url(value: &str) -> Option<String> {
    let found = url_pattern().find(value)?.as_str();
    let trimmed = found.trim_end_matches([')', ']', '}', '"', '\'']);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Хост URL в нижнем регистре без префикса `www.`.
pub fn url_host(value: &str) -> Option<String> {
    let parsed = Url::parse(value).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    Some(host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

/// Первый доменоподобный токен из метаданных (`DomainFromMetadata`).
pub fn domain_from_metadata(value: &str) -> Option<String> {
    let captured = domain_pattern().captures(value)?;
    captured.get(1).map(|item| item.as_str().to_lowercase())
}

/// Текстовая нормализация метаданных: нижний регистр, любые не-буквы и
/// не-цифры сжимаются в пробел, края обрезаются.
pub fn normalize_metadata_text(value: &str) -> String {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r"[^\p{L}\p{N}]+").expect("static metadata normalize regex"));
    pattern.replace_all(&value.to_lowercase(), " ").trim().to_string()
}

/// Поддерживаемый хост → платформа. `None` означает «нет правила».
pub fn platform_from_host(host: &str) -> Option<Platform> {
    let matches = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    if matches("twitch.tv") {
        return Some(Platform::Twitch);
    }
    if matches("kick.com") {
        return Some(Platform::Kick);
    }
    if matches("vkvideo.ru") {
        return Some(Platform::VkVideo);
    }
    if matches("rutube.ru") {
        return Some(Platform::Rutube);
    }
    if matches("kinopoisk.ru") {
        return Some(Platform::Kinopoisk);
    }
    if host == "music.yandex.ru" || host == "music.yandex.com" || matches("music.yandex.ru") {
        return Some(Platform::Yandex);
    }
    if matches("music.apple.com") {
        return Some(Platform::Apple);
    }
    if matches("soundcloud.com") {
        return Some(Platform::SoundCloud);
    }
    if matches("spotify.com") {
        return Some(Platform::Spotify);
    }
    // Legacy URL-first список не покрывал эти провайдерные хосты, поэтому URL
    // со схемой классифицировался как «Браузер». Правила добавляют только
    // ранее отсутствующие домены и не меняют порядок legacy.
    if host == "music.amazon.com" || matches("amazonmusic.com") {
        return Some(Platform::AmazonMusic);
    }
    if matches("deezer.com") {
        return Some(Platform::Deezer);
    }
    if matches("tidal.com") {
        return Some(Platform::Tidal);
    }
    if matches("zvuk.com") {
        return Some(Platform::SberZvuk);
    }
    if matches("disneyplus.com") {
        return Some(Platform::DisneyPlus);
    }
    if matches("netflix.com") {
        return Some(Platform::Netflix);
    }
    if host == "music.youtube.com" {
        return Some(Platform::YouTubeMusic);
    }
    if matches("youtube.com") {
        return Some(Platform::YouTube);
    }
    None
}

/// Платформа по полному URL страницы.
///
/// Legacy URL-first список хостов не знал про `vk.com/audio` и `vk.com/video`:
/// URL со схемой классифицировался как «Браузер», хотя тот же текст без схемы
/// давал VK Музыку/Видео. Здесь путь учитывается явно.
pub fn platform_from_page_url(value: &str) -> Option<Platform> {
    let parsed = Url::parse(value.trim()).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host == "vk.com" || host.ends_with(".vk.com") {
        let path = parsed.path().to_lowercase();
        if path.starts_with("/audio") || path.starts_with("/music") {
            return Some(Platform::VkMusic);
        }
        if path.starts_with("/video") {
            return Some(Platform::VkVideo);
        }
    }
    platform_from_host(&host)
}

/// Правила AUMID/процесса desktop-плееров.
///
/// Яндекс обрабатывается отдельно: его маркеры шире (`yandex.desktop.music`),
/// а голый `yandex` в браузерных маркерах запрещён.
const AUMID_RULES: [(&[&str], Platform); 8] = [
    (&["applemusic", "apple.music", "apple music"], Platform::Apple),
    (&["spotify"], Platform::Spotify),
    (&["soundcloud"], Platform::SoundCloud),
    (
        &["youtube.music", "youtubemusic", "youtube music"],
        Platform::YouTubeMusic,
    ),
    (&["amazonmusic", "amazon music"], Platform::AmazonMusic),
    (&["deezer"], Platform::Deezer),
    (&["tidal"], Platform::Tidal),
    (&["zvuk", "sber zvuk"], Platform::SberZvuk),
];

/// Совпавший AUMID-маркер и платформа.
fn aumid_match(value: &str) -> Option<(&'static str, Platform)> {
    // Маркеры AUMID/процессов — ASCII, поэтому Unicode-нормализация не нужна.
    let value = value.to_ascii_lowercase();
    if let Some(marker) = crate::platform::YANDEX_MUSIC_MARKERS
        .iter()
        .find(|marker| value.contains(**marker))
    {
        return Some((marker, Platform::Yandex));
    }
    for (markers, platform) in AUMID_RULES {
        if let Some(marker) = markers.iter().find(|marker| value.contains(**marker)) {
            return Some((marker, platform));
        }
    }
    None
}

/// Определяет платформу по AUMID/процессу.
pub fn platform_from_aumid(source: &str) -> Option<Platform> {
    aumid_match(source).map(|(_, platform)| platform)
}

/// Текстовые маркеры (без URL и AUMID). Порядок повторяет legacy.
pub fn platform_from_text(value: &str) -> Option<Platform> {
    platform_from_text_traced(value).map(|(platform, _)| platform)
}

/// То же, что [`platform_from_text`], но возвращает сработавший маркер —
/// для диагностики `/diagnostics` и логов.
pub fn platform_from_text_traced(value: &str) -> Option<(Platform, &'static str)> {
    let value = value.to_lowercase();
    let contains = |marker: &str| value.contains(marker);
    let word = |marker: &'static str| word_pattern(marker).is_match(&value).then_some(marker);
    let first = |markers: &[&'static str]| markers.iter().copied().find(|marker| contains(marker));

    if let Some(marker) = first(&["music.yandex", "yandex music", "яндекс музыка"]) {
        return Some((Platform::Yandex, marker));
    }
    if let Some(marker) = first(&["music.apple", "apple music", "applemusic"]) {
        return Some((Platform::Apple, marker));
    }
    if let Some(marker) = first(&["soundcloud.com"]).or_else(|| word("soundcloud")) {
        return Some((Platform::SoundCloud, marker));
    }
    if let Some(marker) = first(&["open.spotify"]).or_else(|| word("spotify")) {
        return Some((Platform::Spotify, marker));
    }
    if let Some(marker) = first(&["music.youtube", "youtube music", "ytmusic"]) {
        return Some((Platform::YouTubeMusic, marker));
    }
    if let Some(marker) = first(&["vkvideo", "vk video", "vk видео", "vk.com/video"]) {
        return Some((Platform::VkVideo, marker));
    }
    if let Some(marker) = first(&["vk музыка", "vk.com/music", "vk.com/audio"]) {
        return Some((Platform::VkMusic, marker));
    }
    if let Some(marker) = first(&["music.amazon", "amazon music"]) {
        return Some((Platform::AmazonMusic, marker));
    }
    if let Some(marker) = word("deezer") {
        return Some((Platform::Deezer, marker));
    }
    if let Some(marker) = word("tidal") {
        return Some((Platform::Tidal, marker));
    }
    if let Some(marker) = first(&["zvuk", "сбер звук", "sber zvuk"]) {
        return Some((Platform::SberZvuk, marker));
    }
    if let Some(marker) = first(&["twitch.tv"]).or_else(|| word("twitch")) {
        return Some((Platform::Twitch, marker));
    }
    if let Some(marker) = first(&[
        "kick.com",
        "kick streaming",
        " - kick",
        "on kick",
        "watch live on kick",
    ]) {
        return Some((Platform::Kick, marker));
    }
    if let Some(marker) = first(&["rutube.ru"]).or_else(|| word("rutube")) {
        return Some((Platform::Rutube, marker));
    }
    if let Some(marker) = first(&["disneyplus.com", "disney+"]) {
        return Some((Platform::DisneyPlus, marker));
    }
    if let Some(marker) = first(&["netflix.com"]).or_else(|| word("netflix")) {
        return Some((Platform::Netflix, marker));
    }
    if let Some(marker) = first(&["kinopoisk.ru", "кинопоиск"]).or_else(|| word("kinopoisk")) {
        return Some((Platform::Kinopoisk, marker));
    }
    if let Some(marker) = first(&["youtube.com", "youtube"]) {
        return Some((Platform::YouTube, marker));
    }
    None
}

/// Как классифицирован источник: desktop-плеер, браузер или неизвестно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Desktop,
    Browser,
    Unknown,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Browser => "browser",
            Self::Unknown => "unknown",
        }
    }
}

/// На каком шаге [`platform_from_source`] принял решение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionStep {
    Aumid,
    PageUrl,
    GenericUrlBrowser,
    TextMarker,
    BrowserFallback,
    Unsupported,
}

impl DetectionStep {
    pub fn label(self) -> &'static str {
        match self {
            Self::Aumid => "aumid",
            Self::PageUrl => "page-url",
            Self::GenericUrlBrowser => "generic-url-browser",
            Self::TextMarker => "text-marker",
            Self::BrowserFallback => "browser-fallback",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Полная трасса классификации источника.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub platform: Option<Platform>,
    pub step: DetectionStep,
    pub source_kind: SourceKind,
    pub url_host: Option<String>,
    pub matched_marker: Option<String>,
}

impl Detection {
    pub fn platform_label(&self) -> &'static str {
        self.platform.map(Platform::key).unwrap_or("unsupported")
    }
}

/// Источник как desktop-плеер, браузер или неизвестное приложение.
pub fn source_kind(source: &str) -> SourceKind {
    if platform_from_aumid(source).is_some() {
        SourceKind::Desktop
    } else if crate::platform::is_browser_source(source) {
        SourceKind::Browser
    } else {
        SourceKind::Unknown
    }
}

/// Полный конвейер `PlatformFromSource` с трассировкой.
///
/// Порядок: AUMID desktop-плеера → URL страницы → текстовые маркеры →
/// браузерный fallback. AUMID проверяется первым, потому что окно на переднем
/// плане (и его URL) может принадлежать другому приложению.
pub fn detect_platform(source: &str, window_title: &str) -> Detection {
    let source_kind = source_kind(source);
    let page_url = extract_url(window_title);
    let url_host = page_url.as_deref().and_then(url_host);
    let detection = |platform, step, matched_marker| Detection {
        platform,
        step,
        source_kind,
        url_host: url_host.clone(),
        matched_marker,
    };

    // Desktop players are identified from their own AUMID/process first: the
    // foreground window may belong to a completely different browser tab, and
    // an unrelated URL in that title must not relabel the player as a browser.
    if let Some((marker, platform)) = aumid_match(source) {
        return detection(Some(platform), DetectionStep::Aumid, Some(marker.to_string()));
    }
    // A real URL on a supported host is authoritative for browser sessions.
    if let Some(platform) = page_url.as_deref().and_then(platform_from_page_url) {
        return detection(
            Some(platform),
            DetectionStep::PageUrl,
            Some("url-host".to_string()),
        );
    }
    // A real URL on an unsupported host is still a browser, even if the page
    // title happens to contain another provider's marketing text.
    if page_url.is_some() && source_kind == SourceKind::Browser {
        return detection(
            Some(Platform::Browser),
            DetectionStep::GenericUrlBrowser,
            Some("unsupported-url-host".to_string()),
        );
    }
    if let Some((platform, marker)) = platform_from_text_traced(&text_value(source, window_title)) {
        return detection(
            Some(platform),
            DetectionStep::TextMarker,
            Some(marker.to_string()),
        );
    }
    if source_kind == SourceKind::Browser {
        return detection(
            Some(Platform::Browser),
            DetectionStep::BrowserFallback,
            Some("browser-process".to_string()),
        );
    }
    detection(None, DetectionStep::Unsupported, None)
}

/// Полный конвейер `PlatformFromSource`.
///
/// `None` соответствует legacy-«Медиаплееру»: такие треки не публикуются.
pub fn platform_from_source(source: &str, window_title: &str) -> Option<Platform> {
    detect_platform(source, window_title).platform
}

/// Нормализация значения омнибокса (`NormalizeBrowserUrl`).
///
/// Chrome скрывает схему, поэтому `vkvideo.ru/video-123` считается валидным
/// URL-свидетельством и получает префикс `https://`.
pub fn normalize_browser_url(value: &str) -> Option<String> {
    let candidate = value.trim();
    if candidate.is_empty() {
        return None;
    }
    if let Ok(absolute) = Url::parse(candidate)
        && absolute.has_host()
        && matches!(absolute.scheme(), "http" | "https")
    {
        return Some(absolute.to_string());
    }
    if !bare_host_pattern().is_match(candidate) {
        return None;
    }
    let with_scheme = format!("https://{candidate}");
    Url::parse(&with_scheme)
        .ok()
        .filter(Url::has_host)
        .map(|url| url.to_string())
}

/// Источник считается браузерным (Chrome, Edge, Firefox, Opera, Brave,
/// Vivaldi, Yandex).
pub fn is_browser_source_value(source: &str) -> bool {
    is_browser_source(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Таблица из `--self-test` legacy bridge, включая исправленные строки.
    const SELF_TEST_CASES: [(&str, &str, Option<Platform>); 23] = [
        (
            "chrome.exe",
            "track — SoundCloud soundcloud.com",
            Some(Platform::SoundCloud),
        ),
        ("chrome.exe", "open.spotify.com", Some(Platform::Spotify)),
        ("chrome.exe", "music.apple.com", Some(Platform::Apple)),
        ("chrome.exe", "music.youtube.com", Some(Platform::YouTubeMusic)),
        (
            "chrome.exe",
            "www.youtube.com/watch?v=test",
            Some(Platform::YouTube),
        ),
        ("chrome.exe", "music.yandex.ru", Some(Platform::Yandex)),
        ("chrome.exe", "vkvideo.ru", Some(Platform::VkVideo)),
        (
            "chrome.exe",
            "VK Видео — смотреть онлайн бесплатно",
            Some(Platform::VkVideo),
        ),
        ("chrome.exe", "vk.com/audio", Some(Platform::VkMusic)),
        ("chrome.exe", "music.amazon.com", Some(Platform::AmazonMusic)),
        ("chrome.exe", "deezer.com", Some(Platform::Deezer)),
        ("chrome.exe", "tidal.com", Some(Platform::Tidal)),
        ("chrome.exe", "zvuk.com", Some(Platform::SberZvuk)),
        ("chrome.exe", "twitch.tv", Some(Platform::Twitch)),
        ("chrome.exe", "kick.com", Some(Platform::Kick)),
        ("chrome.exe", "rutube.ru", Some(Platform::Rutube)),
        (
            "chrome.exe",
            "Чистота понимания LIVE - смотреть видео онлайн на RUTUBE",
            Some(Platform::Rutube),
        ),
        ("chrome.exe", "disneyplus.com", Some(Platform::DisneyPlus)),
        ("chrome.exe", "netflix.com", Some(Platform::Netflix)),
        ("chrome.exe", "kinopoisk.ru", Some(Platform::Kinopoisk)),
        (
            "chrome.exe",
            "Коп-звезда (2026) смотреть сериал онлайн — Кинопоиск",
            Some(Platform::Kinopoisk),
        ),
        ("chrome.exe", "unknown.example", Some(Platform::Browser)),
        (
            "AppleMusic.exe",
            "Kinopoisk - unrelated foreground window",
            Some(Platform::Apple),
        ),
    ];

    #[test]
    fn legacy_self_test_cases_pass_with_fixed_encoding() {
        for (source, context, expected) in SELF_TEST_CASES {
            assert_eq!(
                platform_from_source(source, context),
                expected,
                "source={source} context={context}"
            );
        }
    }

    #[test]
    fn yandex_desktop_player_wins_over_foreground_kick_window() {
        assert_eq!(
            platform_from_source("YandexMusic", "Kick - unrelated foreground window"),
            Some(Platform::Yandex)
        );
        assert_eq!(Platform::Yandex.canonical_name(), "Яндекс Музыка");
        assert_eq!(Platform::SberZvuk.canonical_name(), "Сбер Звук");
        assert_eq!(Platform::Browser.canonical_name(), "Браузер");
    }

    #[test]
    fn supported_url_beats_marketing_text_in_title() {
        assert_eq!(
            platform_from_source(
                "chrome.exe",
                "https://kick.com/jesusavgn JesusAVGN Stream - Watch Live on Twitch"
            ),
            Some(Platform::Kick)
        );
        assert_eq!(
            platform_from_source("chrome.exe", "https://www.youtube.com/watch?v=1 — Yandex Music"),
            Some(Platform::YouTube)
        );
        assert_eq!(
            platform_from_source("chrome.exe", "https://music.yandex.ru/album/1 Kinopoisk - похожи"),
            Some(Platform::Yandex)
        );
        assert_eq!(
            platform_from_source("chrome.exe", "https://music.youtube.com/watch?v=1 YouTube"),
            Some(Platform::YouTubeMusic)
        );
    }

    #[test]
    fn unsupported_url_host_is_a_generic_browser() {
        let github = platform_from_source(
            "chrome.exe",
            "https://github.com/DarkPlayOff/YandexMusicExtMod Yandex Music - mod",
        );
        let unknown = platform_from_source("chrome.exe", "https://github.com/unknown.example");
        assert_eq!(github, Some(Platform::Browser));
        assert_eq!(unknown, Some(Platform::Browser));
        assert_eq!(github, unknown);
    }

    #[test]
    fn unsupported_sources_are_rejected_like_media_player() {
        assert_eq!(platform_from_source("VLC media player", "Some file.mkv"), None);
        assert_eq!(platform_from_source("", ""), None);
        assert_eq!(platform_from_source("Microsoft.ZuneMusic", "Song"), None);
    }

    #[test]
    fn yandex_browser_is_detected_as_browser() {
        assert_eq!(
            platform_from_source(
                "Yandex\\YandexBrowser\\Application\\browser.exe",
                "https://example.com/page"
            ),
            Some(Platform::Browser)
        );
        assert_eq!(
            platform_from_source("firefox.exe", "https://example.com"),
            Some(Platform::Browser)
        );
    }

    #[test]
    fn browser_names_map_to_generic_browser_without_url() {
        assert_eq!(platform_from_source("Chrome", "New Tab"), Some(Platform::Browser));
        assert_eq!(
            platform_from_source("Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge", ""),
            Some(Platform::Browser)
        );
        assert_eq!(platform_from_source("Opera", ""), Some(Platform::Browser));
        assert_eq!(platform_from_source("Vivaldi", ""), Some(Platform::Browser));
    }

    #[test]
    fn desktop_aumids_are_detected_before_text_markers() {
        let cases = [
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", Platform::Spotify),
            ("YandexMusic\\YandexMusic.exe", Platform::Yandex),
            ("AppleMusic.exe", Platform::Apple),
            ("SoundCloud\\SoundCloud.exe", Platform::SoundCloud),
            ("YouTube Music.exe", Platform::YouTubeMusic),
            ("AmazonMusic.exe", Platform::AmazonMusic),
            ("Deezer.exe", Platform::Deezer),
            ("Tidal.exe", Platform::Tidal),
            ("Zvuk.exe", Platform::SberZvuk),
        ];
        for (source, expected) in cases {
            assert_eq!(platform_from_source(source, ""), Some(expected), "{source}");
        }
    }

    #[test]
    fn yandex_music_desktop_aumid_variants_are_yandex_music() {
        // Реальные варианты AUMID/процесса Яндекс Музыки для Windows.
        for source in [
            "YandexMusic",
            "YandexMusic.exe",
            "Yandex.Music",
            "Yandex Music",
            "ru.yandex.desktop.music",
            "ru.yandex.desktop.music_1!App",
            "YandexDesktopMusic",
            "music.yandex.desktop",
        ] {
            let detection = detect_platform(source, "");
            assert_eq!(
                detection.platform,
                Some(Platform::Yandex),
                "{source} must be Yandex Music, got {:?}",
                detection.platform
            );
            assert_eq!(detection.step, DetectionStep::Aumid, "{source}");
            assert_eq!(detection.source_kind, SourceKind::Desktop, "{source}");
            assert_eq!(platform_from_source(source, ""), Some(Platform::Yandex));
        }
    }

    #[test]
    fn yandex_music_desktop_wins_over_foreground_url_and_browser_markers() {
        // Окно на переднем плане может содержать чужой URL — desktop-плеер
        // всё равно должен остаться Яндекс Музыкой, а не «Браузером».
        for title in [
            "https://example.com/unrelated",
            "https://github.com/DarkPlayOff/YandexMusicExtMod",
            "Kinopoisk - похожи",
        ] {
            let detection = detect_platform("Yandex Music", title);
            assert_eq!(
                detection.platform,
                Some(Platform::Yandex),
                "title={title} trace={detection:?}"
            );
            assert_eq!(detection.step, DetectionStep::Aumid);
            assert_ne!(detection.platform, Some(Platform::Browser));
        }
    }

    #[test]
    fn yandex_browser_stays_a_browser() {
        for source in [
            "YandexBrowser",
            "Yandex\\YandexBrowser\\Application\\browser.exe",
            "Yandex Browser",
            "chrome.exe",
            "msedge.exe",
            "firefox.exe",
        ] {
            let detection = detect_platform(source, "https://example.com/page");
            assert_eq!(
                detection.platform,
                Some(Platform::Browser),
                "{source} trace={detection:?}"
            );
            assert_eq!(detection.source_kind, SourceKind::Browser, "{source}");
        }
    }

    #[test]
    fn detection_trace_explains_each_step() {
        let aumid = detect_platform("YandexMusic", "");
        assert_eq!(aumid.step, DetectionStep::Aumid);
        assert_eq!(aumid.matched_marker.as_deref(), Some("yandexmusic"));
        assert_eq!(aumid.platform_label(), "yandex");

        let url = detect_platform("chrome.exe", "https://music.yandex.ru/album/1");
        assert_eq!(url.step, DetectionStep::PageUrl);
        assert_eq!(url.url_host.as_deref(), Some("music.yandex.ru"));

        let generic = detect_platform("chrome.exe", "https://example.com/x");
        assert_eq!(generic.step, DetectionStep::GenericUrlBrowser);
        assert_eq!(generic.platform, Some(Platform::Browser));

        let text = detect_platform("chrome.exe", "ДИНАСТИЯ — Яндекс Музыка");
        assert_eq!(text.step, DetectionStep::TextMarker);
        assert_eq!(text.matched_marker.as_deref(), Some("яндекс музыка"));

        let fallback = detect_platform("firefox.exe", "New Tab");
        assert_eq!(fallback.step, DetectionStep::BrowserFallback);

        let unsupported = detect_platform("vlc.exe", "file.mkv");
        assert_eq!(unsupported.step, DetectionStep::Unsupported);
        assert_eq!(unsupported.platform, None);
        assert_eq!(unsupported.source_kind, SourceKind::Unknown);
    }

    #[test]
    fn browser_url_normalization_matches_legacy() {
        assert_eq!(
            normalize_browser_url("vkvideo.ru/video-123").as_deref(),
            Some("https://vkvideo.ru/video-123")
        );
        assert_eq!(
            normalize_browser_url("rutube.ru/video/abc/").as_deref(),
            Some("https://rutube.ru/video/abc/")
        );
        assert_eq!(
            normalize_browser_url("kick.com/channel").as_deref(),
            Some("https://kick.com/channel")
        );
        assert_eq!(
            normalize_browser_url("soundcloud.com/artist/track").as_deref(),
            Some("https://soundcloud.com/artist/track")
        );
        assert_eq!(
            normalize_browser_url("https://music.yandex.ru/home").as_deref(),
            Some("https://music.yandex.ru/home")
        );
        assert_eq!(normalize_browser_url("maybe a search query"), None);
        assert_eq!(normalize_browser_url("   "), None);
        assert_eq!(normalize_browser_url("file:///C:/x"), None);
        assert_eq!(normalize_browser_url("javascript:alert(1)"), None);
    }

    #[test]
    fn url_extraction_trims_trailing_punctuation() {
        assert_eq!(
            extract_url("(see https://kick.com/x)").as_deref(),
            Some("https://kick.com/x")
        );
        assert_eq!(
            extract_url("https://music.yandex.ru/album/1\"").as_deref(),
            Some("https://music.yandex.ru/album/1")
        );
        assert_eq!(extract_url("no link here"), None);
    }

    #[test]
    fn domain_and_host_helpers_normalize_www_and_case() {
        assert_eq!(
            domain_from_metadata("Some https://WWW.Music.Yandex.ru/home page").as_deref(),
            Some("music.yandex.ru")
        );
        assert_eq!(
            url_host("https://www.Twitch.tv/foo"),
            Some("twitch.tv".to_string())
        );
        assert_eq!(domain_from_metadata("no domain"), None);
    }

    #[test]
    fn provider_urls_with_scheme_are_detected() {
        for (url, expected) in [
            ("https://music.amazon.com/tracks/1", Platform::AmazonMusic),
            ("https://www.deezer.com/track/1", Platform::Deezer),
            ("https://tidal.com/browse/track/1", Platform::Tidal),
            ("https://zvuk.com/track/1", Platform::SberZvuk),
            ("https://www.disneyplus.com/series/x/1", Platform::DisneyPlus),
            ("https://www.netflix.com/watch/1", Platform::Netflix),
        ] {
            assert_eq!(platform_from_source("chrome.exe", url), Some(expected), "{url}");
        }
    }

    #[test]
    fn vk_paths_are_detected_from_full_urls() {
        assert_eq!(
            platform_from_source("chrome.exe", "https://vk.com/audio?q=creamsoda"),
            Some(Platform::VkMusic)
        );
        assert_eq!(
            platform_from_source("chrome.exe", "https://vk.com/video-123"),
            Some(Platform::VkVideo)
        );
        assert_eq!(
            platform_from_source("chrome.exe", "https://vk.com/feed"),
            Some(Platform::Browser)
        );
    }

    #[test]
    fn mojibake_literals_are_never_produced() {
        for (source, context, expected) in SELF_TEST_CASES {
            let actual = platform_from_source(source, context);
            assert_eq!(actual, expected);
            if let Some(platform) = actual {
                let name = platform.canonical_name();
                assert!(
                    !name.contains('\u{0420}') && !name.contains('\u{0401}'),
                    "{name} looks double decoded"
                );
            }
        }
    }
}
