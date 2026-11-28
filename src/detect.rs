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

use std::sync::OnceLock;

use regex::Regex;
use url::Url;

use crate::platform::{Platform, is_browser_source};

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

/// Определяет платформу по AUMID/процессу.
pub fn platform_from_aumid(source: &str) -> Option<Platform> {
    let value = source.to_lowercase();
    if value.contains("applemusic") || value.contains("apple.music") {
        return Some(Platform::Apple);
    }
    if value.contains("yandexmusic") || value.contains("yandex.music") {
        return Some(Platform::Yandex);
    }
    if value.contains("spotify") {
        return Some(Platform::Spotify);
    }
    if value.contains("soundcloud") {
        return Some(Platform::SoundCloud);
    }
    if value.contains("youtube.music") || value.contains("youtubemusic") {
        return Some(Platform::YouTubeMusic);
    }
    if value.contains("amazonmusic") {
        return Some(Platform::AmazonMusic);
    }
    if value.contains("deezer") {
        return Some(Platform::Deezer);
    }
    if value.contains("tidal") {
        return Some(Platform::Tidal);
    }
    if value.contains("zvuk") {
        return Some(Platform::SberZvuk);
    }
    None
}

/// Текстовые маркеры (без URL и AUMID). Порядок повторяет legacy.
pub fn platform_from_text(value: &str) -> Option<Platform> {
    let value = value.to_lowercase();
    if value.contains("music.yandex") || value.contains("yandex music") || value.contains("яндекс музыка")
    {
        return Some(Platform::Yandex);
    }
    if value.contains("music.apple") || value.contains("apple music") || value.contains("applemusic") {
        return Some(Platform::Apple);
    }
    if value.contains("soundcloud.com") || word_pattern("soundcloud").is_match(&value) {
        return Some(Platform::SoundCloud);
    }
    if value.contains("open.spotify") || word_pattern("spotify").is_match(&value) {
        return Some(Platform::Spotify);
    }
    if value.contains("music.youtube") || value.contains("youtube music") || value.contains("ytmusic") {
        return Some(Platform::YouTubeMusic);
    }
    if value.contains("vkvideo")
        || value.contains("vk video")
        || value.contains("vk видео")
        || value.contains("vk.com/video")
    {
        return Some(Platform::VkVideo);
    }
    if value.contains("vk музыка") || value.contains("vk.com/music") || value.contains("vk.com/audio") {
        return Some(Platform::VkMusic);
    }
    if value.contains("music.amazon") || value.contains("amazon music") {
        return Some(Platform::AmazonMusic);
    }
    if word_pattern("deezer").is_match(&value) {
        return Some(Platform::Deezer);
    }
    if word_pattern("tidal").is_match(&value) {
        return Some(Platform::Tidal);
    }
    if value.contains("zvuk") || value.contains("сбер звук") || value.contains("sber zvuk") {
        return Some(Platform::SberZvuk);
    }
    if value.contains("twitch.tv") || word_pattern("twitch").is_match(&value) {
        return Some(Platform::Twitch);
    }
    if value.contains("kick.com")
        || value.contains("kick streaming")
        || value.contains(" - kick")
        || value.contains("on kick")
        || value.contains("watch live on kick")
    {
        return Some(Platform::Kick);
    }
    if value.contains("rutube.ru") || word_pattern("rutube").is_match(&value) {
        return Some(Platform::Rutube);
    }
    if value.contains("disneyplus.com") || value.contains("disney+") {
        return Some(Platform::DisneyPlus);
    }
    if value.contains("netflix.com") || word_pattern("netflix").is_match(&value) {
        return Some(Platform::Netflix);
    }
    if value.contains("kinopoisk.ru")
        || value.contains("кинопоиск")
        || word_pattern("kinopoisk").is_match(&value)
    {
        return Some(Platform::Kinopoisk);
    }
    if value.contains("youtube.com") || value.contains("youtube") {
        return Some(Platform::YouTube);
    }
    None
}

/// Полный конвейер `PlatformFromSource`.
///
/// `None` соответствует legacy-«Медиаплееру»: такие треки не публикуются.
pub fn platform_from_source(source: &str, window_title: &str) -> Option<Platform> {
    let source_value = source.to_lowercase();
    let combined = format!("{source} {window_title}").to_lowercase();
    let page_url = extract_url(window_title);
    if let Some(platform) = page_url.as_deref().and_then(platform_from_page_url) {
        return Some(platform);
    }
    // A real URL on an unsupported host is still a browser, even if the page
    // title happens to contain another provider's marketing text.
    if page_url.is_some() && is_browser_source(&source_value) {
        return Some(Platform::Browser);
    }
    // Desktop players are identified from their own AUMID/process first: the
    // foreground window may belong to a completely different browser tab.
    if let Some(platform) = platform_from_aumid(source) {
        return Some(platform);
    }
    if let Some(platform) = platform_from_text(&combined) {
        return Some(platform);
    }
    if is_browser_source(&source_value) {
        return Some(Platform::Browser);
    }
    None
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
    if let Ok(absolute) = Url::parse(candidate) {
        if absolute.has_host() && matches!(absolute.scheme(), "http" | "https") {
            return Some(absolute.to_string());
        }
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
