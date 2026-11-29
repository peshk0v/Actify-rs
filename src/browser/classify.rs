//! Браузерные подсказки и вывод платформы по заголовку/каталогу.
//!
//! Правило первого шага повторяет legacy: URL страницы сильнее слов в
//! заголовке. Поэтому `https://kick.com/...` с заголовком «Watch Live on
//! Twitch» остаётся Kick.

use std::sync::OnceLock;

use regex::Regex;

use crate::model::Track;
use crate::platform::Platform;

fn rule(patterns: &'static [&'static str]) -> &'static Regex {
    // Паттерны статичны, поэтому компилируем один раз на набор.
    static CACHE: std::sync::Mutex<Vec<(&'static [&'static str], &'static Regex)>> =
        std::sync::Mutex::new(Vec::new());
    if let Ok(cache) = CACHE.lock()
        && let Some((_, compiled)) = cache.iter().find(|(key, _)| std::ptr::eq(*key, patterns))
    {
        return compiled;
    }
    let joined = patterns
        .iter()
        .map(|item| format!("(?:{item})"))
        .collect::<Vec<_>>()
        .join("|");
    let compiled: &'static Regex = Box::leak(Box::new(
        Regex::new(&format!("(?i){joined}")).expect("static hint regex"),
    ));
    if let Ok(mut cache) = CACHE.lock() {
        cache.push((patterns, compiled));
    }
    compiled
}

const YANDEX_MUSIC: &[&str] = &[r"music\.yandex", r"yandex music"];
const APPLE_MUSIC: &[&str] = &[r"music\.apple", r"apple music"];
const SOUNDCLOUD: &[&str] = &["soundcloud"];
const YOUTUBE_MUSIC: &[&str] = &[r"music\.youtube", r"youtube music", "ytmusic"];
const VK_VIDEO: &[&str] = &[r"vkvideo", r"vk\.com/video"];
const VK_MUSIC: &[&str] = &[r"vk\.com/(?:music|audio)"];
const RUTUBE: &[&str] = &["rutube"];
const KINOPOISK: &[&str] = &["kinopoisk"];
const KICK: &[&str] = &[r"kick(?:\.com)?"];
const TWITCH: &[&str] = &[r"twitch(?:\.tv)?"];
const YOUTUBE: &[&str] = &[r"youtube\.com|youtube"];
const SPOTIFY: &[&str] = &["spotify|open\\.spotify"];
const AMAZON_MUSIC: &[&str] = &[r"music\.amazon", "amazon music", "amazonmusic"];
const DEEZER: &[&str] = &[r"\bdeezer\b"];
const TIDAL: &[&str] = &[r"\btidal\b"];
const ZVUK: &[&str] = &["zvuk|сбер звук|sber zvuk"];
const DISNEY: &[&str] = &["disneyplus", r"disney\+"];
const NETFLIX: &[&str] = &[r"\bnetflix\b"];

const YANDEX_MUSIC_TEXT: &[&str] = &[r"music\.yandex", r"yandex music", "яндекс музыка"];
const APPLE_MUSIC_TEXT: &[&str] = &[r"music\.apple", r"apple music"];
const SOUNDCLOUD_TEXT: &[&str] = &["soundcloud"];
const YOUTUBE_MUSIC_TEXT: &[&str] = &[r"music\.youtube", r"youtube music", "ytmusic"];
const VK_VIDEO_TEXT: &[&str] = &[r"vkvideo", "vk видео", "vk video", r"vk\.com/video"];
const VK_MUSIC_TEXT: &[&str] = &[r"vk\.com/(?:music|audio)", "vk музыка"];
const RUTUBE_TEXT: &[&str] = &["rutube"];
const KINOPOISK_TEXT: &[&str] = &["kinopoisk", "кинопоиск"];
const TWITCH_TEXT: &[&str] = &[r"twitch(?:\.tv)?"];
const KICK_TEXT: &[&str] = &[r"kick(?:\.com)?", "watch live on kick"];
const YOUTUBE_TEXT: &[&str] = &[r"youtube\.com|youtube"];
const SPOTIFY_TEXT: &[&str] = &["spotify|open\\.spotify"];

/// Подсказка платформы по данным браузерного трека (`browserPlatformHint`).
///
/// `youtube.com/watch` — это YouTube-видео, а не музыка: музыкальная вкладка
/// живёт на `music.youtube.com`, и без этого правила любой клип из браузера
/// помечался как YouTube Music.
pub fn browser_platform_hint(
    source_url: Option<&str>,
    site: Option<&str>,
    source_context: Option<&str>,
) -> Option<Platform> {
    let url_value = format!("{} {}", source_url.unwrap_or_default(), site.unwrap_or_default()).to_lowercase();
    // URL выбранной страницы сильнее слов в заголовке вкладки.
    if let Some(platform) = youtube_host_platform(source_url.or(site)) {
        return Some(platform);
    }
    const URL_RULES: [(&[&str], Platform); 18] = [
        (YANDEX_MUSIC, Platform::Yandex),
        (APPLE_MUSIC, Platform::Apple),
        (SOUNDCLOUD, Platform::SoundCloud),
        (YOUTUBE_MUSIC, Platform::YouTubeMusic),
        (VK_VIDEO, Platform::VkVideo),
        (VK_MUSIC, Platform::VkMusic),
        (RUTUBE, Platform::Rutube),
        (KINOPOISK, Platform::Kinopoisk),
        (KICK, Platform::Kick),
        (TWITCH, Platform::Twitch),
        (YOUTUBE, Platform::YouTube),
        (SPOTIFY, Platform::Spotify),
        (AMAZON_MUSIC, Platform::AmazonMusic),
        (DEEZER, Platform::Deezer),
        (TIDAL, Platform::Tidal),
        (ZVUK, Platform::SberZvuk),
        (DISNEY, Platform::DisneyPlus),
        (NETFLIX, Platform::Netflix),
    ];
    for (patterns, platform) in URL_RULES {
        if rule(patterns).is_match(&url_value) {
            return Some(platform);
        }
    }
    if url_value.contains("https://") || url_value.contains("http://") {
        return Some(Platform::Browser);
    }
    let context = source_context.unwrap_or_default().to_lowercase();
    if rule(KICK).is_match(&context) || context.contains("watch live on kick") {
        return Some(Platform::Kick);
    }
    if rule(TWITCH).is_match(&context) {
        return Some(Platform::Twitch);
    }
    let value = format!(
        "{} {} {}",
        source_url.unwrap_or_default(),
        site.unwrap_or_default(),
        source_context.unwrap_or_default()
    )
    .to_lowercase();
    const TEXT_RULES: [(&[&str], Platform); 18] = [
        (YANDEX_MUSIC_TEXT, Platform::Yandex),
        (APPLE_MUSIC_TEXT, Platform::Apple),
        (SOUNDCLOUD_TEXT, Platform::SoundCloud),
        (YOUTUBE_MUSIC_TEXT, Platform::YouTubeMusic),
        (VK_VIDEO_TEXT, Platform::VkVideo),
        (VK_MUSIC_TEXT, Platform::VkMusic),
        (RUTUBE_TEXT, Platform::Rutube),
        (KINOPOISK_TEXT, Platform::Kinopoisk),
        (TWITCH_TEXT, Platform::Twitch),
        (KICK_TEXT, Platform::Kick),
        (YOUTUBE_TEXT, Platform::YouTube),
        (SPOTIFY_TEXT, Platform::Spotify),
        (AMAZON_MUSIC, Platform::AmazonMusic),
        (DEEZER, Platform::Deezer),
        (TIDAL, Platform::Tidal),
        (ZVUK, Platform::SberZvuk),
        (DISNEY, Platform::DisneyPlus),
        (NETFLIX, Platform::Netflix),
    ];
    for (patterns, platform) in TEXT_RULES {
        if rule(patterns).is_match(&value) {
            return Some(platform);
        }
    }
    None
}

/// Подсказка для готового трека.
pub fn browser_platform_hint_for(track: &Track) -> Option<Platform> {
    browser_platform_hint(
        track.source_url.as_deref(),
        track.site.as_deref(),
        track.source_context.as_deref(),
    )
}

/// YouTube Music и YouTube различаются только хостом: `music.youtube.com`
/// — музыкальная вкладка, остальной `youtube.com` с `watch`/`shorts`/`youtu.be`
/// — видео. Строка без схемы тоже разбирается (`youtube.com/watch?v=…`).
pub fn youtube_host_platform(value: Option<&str>) -> Option<Platform> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    let with_scheme = if value.contains("://") {
        value.to_string()
    } else {
        format!("https://{value}")
    };
    let host = crate::detect::url_host(&with_scheme)?;
    if host == "music.youtube.com" {
        return Some(Platform::YouTubeMusic);
    }
    if host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be" {
        return Some(Platform::YouTube);
    }
    None
}

/// Видео-платформы, которые можно вывести из заголовка (`inferBrowserVideoPlatform`).
pub fn infer_browser_video_platform(
    title: &str,
    artist: &str,
    contextual: Option<Platform>,
) -> Option<Platform> {
    if let Some(platform) = contextual
        && matches!(
            platform,
            Platform::VkVideo
                | Platform::Rutube
                | Platform::Kinopoisk
                | Platform::Twitch
                | Platform::Kick
                | Platform::YouTube
        )
    {
        return Some(platform);
    }
    let value = format!("{title} {artist}").to_lowercase();
    const RULES: [(&str, Platform); 7] = [
        (
            r"\bwatch live on kick\b|\bstream\s*-\s*watch\b.*\bkick\b",
            Platform::Kick,
        ),
        (r"\bkick\.com\b", Platform::Kick),
        (
            r"\btwitch(?:\.tv)?\b|\bstream\s*-\s*watch\b.*\btwitch\b",
            Platform::Twitch,
        ),
        (r"\brutube(?:\.ru)?\b|\brutube\b", Platform::Rutube),
        (
            r"\bvkvideo(?:\.ru)?\b|\bvk видео\b|\bvk video\b",
            Platform::VkVideo,
        ),
        (r"\bкинопоиск\b|\bkinopoisk(?:\.ru)?\b", Platform::Kinopoisk),
        (r"\byoutube\.com\b|\byoutube\b", Platform::YouTube),
    ];
    for (pattern, platform) in RULES {
        if Regex::new(pattern).is_ok_and(|regex| regex.is_match(&value)) {
            return Some(platform);
        }
    }
    None
}

fn normalize_metadata(value: &str) -> String {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r"[^\p{L}\p{N}]+").expect("static normalize regex"));
    pattern.replace_all(&value.to_lowercase(), " ").trim().to_string()
}

/// Скор совпадения внешнего каталога с треком (`externalMatchScore`).
pub fn external_match_score(
    title: &str,
    artist: &str,
    candidate_title: &str,
    candidate_artist: &str,
    duration_ms: u64,
    candidate_duration_ms: u64,
) -> i32 {
    let wanted_title = normalize_metadata(title);
    let found_title = normalize_metadata(candidate_title);
    if wanted_title.is_empty() || found_title.is_empty() {
        return 0;
    }
    let title_score = if found_title == wanted_title {
        120
    } else if found_title.contains(&wanted_title) || wanted_title.contains(&found_title) {
        55
    } else {
        0
    };
    if title_score == 0 {
        return 0;
    }
    let wanted_artist = normalize_metadata(artist);
    if wanted_artist.is_empty() {
        return title_score - 20;
    }
    let found_artist = normalize_metadata(candidate_artist);
    let artist_match = wanted_artist
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .any(|token| found_artist.contains(token));
    let duration_match =
        duration_ms > 0 && candidate_duration_ms > 0 && duration_ms.abs_diff(candidate_duration_ms) <= 2500;
    title_score
        + if artist_match {
            55
        } else if duration_match {
            35
        } else {
            0
        }
}

/// Порог уверенности каталога и минимальный разрыв между кандидатами.
pub const CATALOG_THRESHOLD: i32 = 145;
pub const CATALOG_MIN_GAP: i32 = 20;

/// Честный вывод платформы по результатам каталожных запросов.
///
/// Legacy содержал недостижимую ветку: `if (contextHint) return contextHint`
/// отсекал любые каталоговые пробы. Здесь контекстная подсказка по-прежнему
/// важнее каталога, но при её отсутствии используется консенсус каталогов:
/// порог [`CATALOG_THRESHOLD`] и разрыв [`CATALOG_MIN_GAP`]. Это защищает от
/// ложного переименования браузера: один и тот же релиз есть во всех сервисах.
pub fn infer_catalog_platform(
    context_hint: Option<Platform>,
    mut probes: Vec<(Platform, i32)>,
) -> Option<Platform> {
    if let Some(hint) = context_hint {
        return Some(hint);
    }
    probes.sort_by_key(|item| std::cmp::Reverse(item.1));
    let best = probes.first()?;
    if best.1 < CATALOG_THRESHOLD {
        return None;
    }
    let gap = probes.get(1).map(|second| best.1 - second.1).unwrap_or(i32::MAX);
    if gap < CATALOG_MIN_GAP {
        return None;
    }
    Some(best.0)
}

/// Можно ли отложить классификацию браузера до метаданных.
pub fn can_defer_browser_classification(title: &str, artist: &str, duration_ms: u64) -> bool {
    normalize_metadata(title).chars().count() >= 3
        && (normalize_metadata(artist).chars().count() >= 2 || duration_ms > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_first_hints_match_test_platforms_cases() {
        let cases = [
            (
                Some("https://kick.com/jesusavgn"),
                None,
                Some("JesusAVGN Stream - Watch Live on Twitch"),
                Platform::Kick,
            ),
            (
                Some("https://soundcloud.com/wwoowwoo/villian"),
                None,
                Some("VILLIAN, madk1d"),
                Platform::SoundCloud,
            ),
            (
                Some("https://music.yandex.ru/album/1/track/2"),
                None,
                Some("Kinopoisk - похожи"),
                Platform::Yandex,
            ),
            (
                Some("https://music.youtube.com/watch?v=1"),
                None,
                Some("YouTube"),
                Platform::YouTubeMusic,
            ),
        ];
        for (url, site, context, expected) in cases {
            assert_eq!(
                browser_platform_hint(url, site, context),
                Some(expected),
                "url={url:?} context={context:?}"
            );
        }
    }

    #[test]
    fn unsupported_url_is_a_generic_browser_but_context_can_still_win() {
        assert_eq!(
            browser_platform_hint(Some("https://example.com/watch"), None, Some("Twitch")),
            Some(Platform::Browser)
        );
        // Без URL источником остаётся контекст вкладки.
        assert_eq!(
            browser_platform_hint(None, None, Some("JesusAVGN Stream - Watch Live on Kick")),
            Some(Platform::Kick)
        );
        assert_eq!(
            browser_platform_hint(None, Some("twitch.tv"), None),
            Some(Platform::Twitch)
        );
    }

    #[test]
    fn russian_markers_are_supported_in_source_context() {
        assert_eq!(
            browser_platform_hint(None, None, Some("Яндекс Музыка — собираем музыку")),
            Some(Platform::Yandex)
        );
        assert_eq!(
            browser_platform_hint(None, None, Some("VK Видео — смотреть онлайн")),
            Some(Platform::VkVideo)
        );
        assert_eq!(
            browser_platform_hint(None, None, Some("Фильм — Кинопоиск")),
            Some(Platform::Kinopoisk)
        );
        assert_eq!(browser_platform_hint(None, None, Some("Новая вкладка")), None);
    }

    #[test]
    fn audio_video_and_music_hosts_do_not_cross_match() {
        assert_eq!(
            browser_platform_hint(Some("https://vk.com/audio?q=x"), None, None),
            Some(Platform::VkMusic)
        );
        assert_eq!(
            browser_platform_hint(Some("https://vk.com/video-1"), None, None),
            Some(Platform::VkVideo)
        );
        assert_eq!(
            browser_platform_hint(Some("https://music.youtube.com/"), None, None),
            Some(Platform::YouTubeMusic)
        );
        assert_eq!(
            browser_platform_hint(Some("https://www.youtube.com/"), None, None),
            Some(Platform::YouTube)
        );
    }

    #[test]
    fn video_inference_uses_context_then_title() {
        assert_eq!(
            infer_browser_video_platform("anything", "", Some(Platform::Kick)),
            Some(Platform::Kick)
        );
        assert_eq!(
            infer_browser_video_platform("JesusAVGN Stream - Watch Live on Kick", "", None),
            Some(Platform::Kick)
        );
        assert_eq!(
            infer_browser_video_platform("Best stream - Twitch", "", None),
            Some(Platform::Twitch)
        );
        assert_eq!(
            infer_browser_video_platform("Чистота понимания LIVE", "", None),
            None
        );
        assert_eq!(
            infer_browser_video_platform("Фильм смотреть онлайн — Кинопоиск", "", None),
            Some(Platform::Kinopoisk)
        );
        // Музыкальная подсказка не превращает трек в видео.
        assert_eq!(
            infer_browser_video_platform("Song", "Artist", Some(Platform::Spotify)),
            None
        );
    }

    #[test]
    fn external_match_score_matches_legacy_thresholds() {
        assert_eq!(
            external_match_score("Song", "Artist", "Song", "Artist", 0, 0),
            120 + 55
        );
        assert_eq!(
            external_match_score("Song", "Artist", "Song (Remastered)", "", 0, 0),
            55
        );
        assert_eq!(
            external_match_score("Song", "Artist", "Song", "Other", 180_000, 181_000),
            120 + 35
        );
        assert_eq!(
            external_match_score("Song", "Artist", "Different", "Artist", 0, 0),
            0
        );
        assert_eq!(external_match_score("", "Artist", "Song", "Artist", 0, 0), 0);
    }

    #[test]
    fn catalog_consensus_requires_threshold_and_gap() {
        assert_eq!(
            infer_catalog_platform(None, vec![(Platform::Yandex, 200), (Platform::Apple, 150)]),
            Some(Platform::Yandex)
        );
        assert_eq!(
            infer_catalog_platform(None, vec![(Platform::Yandex, 200), (Platform::Apple, 190)]),
            None
        );
        assert_eq!(infer_catalog_platform(None, vec![(Platform::Yandex, 140)]), None);
        assert_eq!(
            infer_catalog_platform(Some(Platform::Spotify), vec![(Platform::Yandex, 200)]),
            Some(Platform::Spotify)
        );
        assert_eq!(infer_catalog_platform(None, Vec::new()), None);
    }

    #[test]
    fn provider_urls_with_scheme_are_hinted() {
        for (url, expected) in [
            ("https://music.amazon.com/tracks/1", Platform::AmazonMusic),
            ("https://www.deezer.com/track/1", Platform::Deezer),
            ("https://tidal.com/browse/track/1", Platform::Tidal),
            ("https://zvuk.com/track/1", Platform::SberZvuk),
            ("https://www.disneyplus.com/series/x/1", Platform::DisneyPlus),
            ("https://www.netflix.com/watch/1", Platform::Netflix),
        ] {
            assert_eq!(
                browser_platform_hint(Some(url), None, None),
                Some(expected),
                "{url}"
            );
        }
    }

    #[test]
    fn youtube_host_decides_between_music_and_video() {
        for (value, expected) in [
            (
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                Some(Platform::YouTube),
            ),
            ("https://youtube.com/shorts/abc", Some(Platform::YouTube)),
            ("https://m.youtube.com/watch?v=1", Some(Platform::YouTube)),
            ("https://youtu.be/dQw4w9WgXcQ", Some(Platform::YouTube)),
            ("youtube.com/watch?v=1", Some(Platform::YouTube)),
            (
                "https://music.youtube.com/watch?v=1",
                Some(Platform::YouTubeMusic),
            ),
            ("https://example.com/youtube", None),
        ] {
            assert_eq!(youtube_host_platform(Some(value)), expected, "{value}");
        }
        assert_eq!(youtube_host_platform(None), None);
        assert_eq!(youtube_host_platform(Some("  ")), None);
        // Видео-страница с заголовком «YouTube Music» из рекомендаций остаётся видео.
        assert_eq!(
            browser_platform_hint(
                Some("https://www.youtube.com/watch?v=1"),
                None,
                Some("YouTube Music — YouTube")
            ),
            Some(Platform::YouTube)
        );
    }

    #[test]
    fn classification_can_be_deferred_only_with_evidence() {
        assert!(can_defer_browser_classification("Song title", "", 1000));
        assert!(can_defer_browser_classification("Song", "Artist", 0));
        assert!(!can_defer_browser_classification("Song title", "", 0));
        assert!(!can_defer_browser_classification("ab", "Artist", 0));
    }
}
