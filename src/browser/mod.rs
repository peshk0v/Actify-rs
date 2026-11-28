//! Браузерный контекст: скоринг окон и вкладок, корреляция медиа-сессии со
//! страницей, CDP и UI Automation.
//!
//! Чистые функции (скоринг, нормализация, выбор контекста) отделены от
//! Windows-слоя, чтобы поведение legacy можно было проверить без браузера.

pub mod cdp;
pub mod classify;
pub mod host;
pub mod uia;

use std::sync::OnceLock;

use regex::Regex;

use crate::detect::platform_from_source;
use crate::platform::Platform;
use crate::windows::window::WindowInfo;

/// Разница в скоринге, начиная с которой окна/вкладки считаются неоднозначными.
pub const AMBIGUITY_MARGIN: i32 = 12;

/// Минимальный скор, при котором foreground-окно считается провайдером.
pub const FOREGROUND_MATCH_THRESHOLD: i32 = 55;

/// Браузерное окно с адресной строкой и заголовками вкладок.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrowserWindow {
    pub handle: i64,
    pub title: String,
    pub url: String,
    pub tabs: Vec<String>,
}

const STOP_WORDS: [&str; 9] = [
    "the", "and", "watch", "live", "stream", "music", "video", "google", "chrome",
];

fn tokens_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"[^\p{L}\p{N}]+").expect("static token regex"))
}

/// Значимые токены строки: нижний регистр, длина ≥ 3, без стоп-слов.
pub fn significant_tokens(value: &str) -> Vec<String> {
    let cleaned = tokens_pattern().replace_all(value, " ");
    let mut tokens: Vec<String> = Vec::new();
    for token in cleaned.split_whitespace() {
        if token.chars().count() < 3 || STOP_WORDS.contains(&token.to_lowercase().as_str()) {
            continue;
        }
        let token = token.to_lowercase();
        if !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    tokens
}

/// Скоринг окна против метаданных трека (`WindowTrackScore`).
pub fn window_track_score(window_title: &str, title: &str, artist: &str, album: &str) -> i32 {
    let value = window_title.trim();
    if value.is_empty() {
        return 0;
    }
    let lower = value.to_lowercase();
    let mut score = 0;
    for (candidate, weight) in [(title, 100), (artist, 45), (album, 45)] {
        let normalized = candidate.trim().to_lowercase();
        if normalized.chars().count() >= 3 && lower.contains(&normalized) {
            score += weight;
        }
    }
    let title_tokens = significant_tokens(title);
    let artist_tokens = significant_tokens(artist);
    let album_tokens = significant_tokens(album);
    let window_tokens = significant_tokens(value);
    let overlaps = |tokens: &[String]| {
        tokens
            .iter()
            .filter(|token| window_tokens.contains(token))
            .count()
    };
    let title_overlap = overlaps(&title_tokens);
    let artist_overlap = overlaps(&artist_tokens);
    let album_overlap = overlaps(&album_tokens);
    if title_overlap > 0 {
        score += 55 + (title_overlap.min(5) as i32) * 12;
    }
    if artist_overlap > 0 {
        score += 35 + (artist_overlap.min(4) as i32) * 10;
    }
    if album_overlap > 0 {
        score += (album_overlap.min(3) as i32) * 8;
    }
    score
}

pub fn window_matches_track(window_title: &str, title: &str, artist: &str, album: &str) -> bool {
    window_track_score(window_title, title, artist, album) > 0
}

/// Есть ли в строке маркер известного провайдера (`HasPlatformMarker`).
pub fn has_platform_marker(value: &str) -> bool {
    let value = value.to_lowercase();
    const MARKERS: [&str; 40] = [
        "yandex",
        "яндекс музыка",
        "apple music",
        "music.apple",
        "soundcloud",
        "soundcloud.com",
        "spotify",
        "open.spotify",
        "youtube music",
        "music.youtube",
        "music.yandex",
        "vk video",
        "vkvideo.ru",
        "vk видео",
        "vkvideo",
        "vk.com/video",
        "vk музыка",
        "vk.com/music",
        "vk.com/audio",
        "amazon music",
        "music.amazon",
        "deezer",
        "tidal",
        "сбер звук",
        "zvuk",
        "twitch",
        "kick",
        "rutube",
        "disney+",
        "disneyplus",
        "netflix",
        "кинопоиск",
        "kinopoisk",
        "youtube.com",
        "youtube",
        "music.youtube.com",
        "vk.com",
        "spotify.com",
        "twitch.tv",
        "kick.com",
    ];
    MARKERS.iter().any(|marker| value.contains(marker))
}

pub fn is_video_browser_context(value: &str) -> bool {
    let value = value.to_lowercase();
    const MARKERS: [&str; 10] = [
        "youtube.com",
        "vkvideo",
        "vk video",
        "rutube",
        "twitch",
        "kick",
        "kinopoisk",
        "netflix",
        "disneyplus",
        "disney+",
    ];
    MARKERS.iter().any(|marker| value.contains(marker))
}

pub fn is_music_browser_context(value: &str) -> bool {
    let value = value.to_lowercase();
    const MARKERS: [&str; 17] = [
        "music.yandex",
        "yandex music",
        "music.apple",
        "apple music",
        "soundcloud",
        "spotify",
        "music.youtube",
        "youtube music",
        "vk.com/music",
        "vk.com/audio",
        "amazon music",
        "music.amazon",
        "deezer",
        "tidal",
        "zvuk",
        "vk музыка",
        "openhzf",
    ];
    MARKERS.iter().any(|marker| value.contains(marker))
}

/// Платформы, которые считаются реальным провайдером, а не generic-браузером.
fn provider_platform(platform: Option<Platform>) -> Option<Platform> {
    match platform {
        Some(Platform::Browser) | None => None,
        other => other,
    }
}

/// Заголовок окна, соответствующего треку (`TrackWindowTitle`).
///
/// Возвращает пустую строку при отсутствии однозначного совпадения: общий
/// браузерный процесс показывает только одну активную вкладку, поэтому
/// одинаково хорошие окна с разными провайдерами не атрибутируются.
pub fn track_window_title(
    title: &str,
    artist: &str,
    album: &str,
    visible: &[WindowInfo],
    browsers: &[BrowserWindow],
) -> String {
    let mut matches: Vec<(String, i32, Option<Platform>)> = Vec::new();
    let push = |window_title: &str, matches: &mut Vec<(String, i32, Option<Platform>)>| {
        let score = window_track_score(window_title, title, artist, album);
        if score > 0 && has_platform_marker(window_title) {
            matches.push((
                window_title.to_string(),
                score,
                platform_from_source("chrome.exe", window_title),
            ));
        }
    };
    for window in visible {
        push(&window.title, &mut matches);
    }
    for window in browsers {
        push(&window.title, &mut matches);
    }
    let Some(best) = matches.iter().max_by_key(|(_, score, _)| *score) else {
        return String::new();
    };
    if best.0.trim().is_empty() {
        return String::new();
    }
    let mut ambiguous: Vec<Platform> = Vec::new();
    for (_, score, platform) in &matches {
        if *score < best.1 - AMBIGUITY_MARGIN {
            continue;
        }
        if let Some(platform) = provider_platform(*platform) {
            if !ambiguous.contains(&platform) {
                ambiguous.push(platform);
            }
        }
    }
    if ambiguous.len() > 1 {
        String::new()
    } else {
        best.0.clone()
    }
}

/// Контекст трека в браузере (`BrowserContextForTrack`).
///
/// `cached_context` — ранее подтверждённый контекст для той же GSMTC-сессии:
/// он сохраняется при переключении фокуса на другое браузерное окно.
pub fn browser_context_for_track(
    title: &str,
    artist: &str,
    album: &str,
    is_preferred: bool,
    windows: &[BrowserWindow],
    preferred_handle: i64,
    cached_context: Option<&str>,
) -> String {
    if windows.is_empty() {
        return String::new();
    }
    let cached = cached_context.map(str::trim).unwrap_or_default();
    if is_preferred && preferred_handle != 0 {
        if let Some(preferred) = windows.iter().find(|window| window.handle == preferred_handle) {
            let window_score = window_track_score(&preferred.title, title, artist, album);
            let tab_score = preferred
                .tabs
                .iter()
                .map(|tab| window_track_score(tab, title, artist, album))
                .max()
                .unwrap_or(0);
            let preferred_tab = preferred.tabs.first().map(String::as_str).unwrap_or("");
            let preferred_context = format!("{} {} {}", preferred.url, preferred.title, preferred_tab);
            let preferred_context = preferred_context.trim();
            let preferred_platform = platform_from_source("chrome.exe", preferred_context);
            if window_score.max(tab_score) >= FOREGROUND_MATCH_THRESHOLD
                && provider_platform(preferred_platform).is_some()
            {
                return preferred_context.to_string();
            }
            let looks_like_music = !artist.trim().is_empty() || !album.trim().is_empty();
            let preferred_is_video = is_video_browser_context(preferred_context);
            let preferred_is_music = is_music_browser_context(preferred_context);
            if provider_platform(preferred_platform).is_some()
                && ((!looks_like_music && !preferred_is_music) || (looks_like_music && !preferred_is_video))
            {
                return preferred_context.to_string();
            }
            return if cached.is_empty() {
                String::new()
            } else {
                cached.to_string()
            };
        }
    }
    if !cached.is_empty() {
        return cached.to_string();
    }

    let tab_matches: Vec<(&BrowserWindow, &String, i32, Option<Platform>)> = windows
        .iter()
        .flat_map(|window| {
            window.tabs.iter().map(move |tab| {
                let score = window_track_score(tab, title, artist, album);
                let platform = platform_from_source("chrome.exe", &format!("{} {tab}", window.url));
                (window, tab, score, platform)
            })
        })
        .filter(|(_, _, score, _)| *score > 0)
        .collect();
    if let Some(best) = tab_matches.iter().max_by_key(|(_, _, score, _)| *score) {
        if !best.1.trim().is_empty() {
            let mut ambiguous: Vec<Platform> = Vec::new();
            for (_, _, score, platform) in &tab_matches {
                if *score < best.2 - AMBIGUITY_MARGIN {
                    continue;
                }
                if let Some(platform) = provider_platform(*platform) {
                    if !ambiguous.contains(&platform) {
                        ambiguous.push(platform);
                    }
                }
            }
            if ambiguous.len() > 1 {
                return String::new();
            }
            let window_score = window_track_score(&best.0.title, title, artist, album);
            if window_score >= best.2 && !best.0.url.trim().is_empty() {
                return format!("{} {}", best.0.url, best.1).trim().to_string();
            }
            return best.1.clone();
        }
    }

    let title_matches: Vec<(&BrowserWindow, i32, Option<Platform>)> = windows
        .iter()
        .map(|window| {
            let score = window_track_score(&window.title, title, artist, album);
            let platform = platform_from_source("chrome.exe", &format!("{} {}", window.url, window.title));
            (window, score, platform)
        })
        .filter(|(_, score, _)| *score > 0)
        .collect();
    let Some(best) = title_matches.iter().max_by_key(|(_, score, _)| *score) else {
        return String::new();
    };
    let mut ambiguous: Vec<Platform> = Vec::new();
    for (_, score, platform) in &title_matches {
        if *score < best.1 - AMBIGUITY_MARGIN {
            continue;
        }
        if let Some(platform) = provider_platform(*platform) {
            if !ambiguous.contains(&platform) {
                ambiguous.push(platform);
            }
        }
    }
    if ambiguous.len() > 1 {
        return String::new();
    }
    if best.0.handle != 0 {
        format!("{} {}", best.0.url, best.0.title).trim().to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(handle: i64, title: &str, url: &str, tabs: &[&str]) -> BrowserWindow {
        BrowserWindow {
            handle,
            title: title.to_string(),
            url: url.to_string(),
            tabs: tabs.iter().map(|tab| (*tab).to_string()).collect(),
        }
    }

    #[test]
    fn tokens_drop_stop_words_short_words_and_duplicates() {
        assert_eq!(
            significant_tokens("The Weeknd — Blinding Lights (Official Video)"),
            vec!["weeknd", "blinding", "lights", "official"]
        );
        assert_eq!(
            significant_tokens("watch live stream music video"),
            Vec::<String>::new()
        );
        assert_eq!(significant_tokens("ab abc ABCD"), vec!["abc", "abcd"]);
    }

    #[test]
    fn window_score_matches_legacy_weights() {
        // Exact title (100) + title token overlap (55) is the typical
        // "browser tab shows the track title" case.
        assert_eq!(
            window_track_score("Blinding Lights - YouTube Music", "Blinding Lights", "", ""),
            100 + 55 + 24
        );
        // Artist-only match with two tokens.
        assert_eq!(
            window_track_score("The Weeknd radio", "Blinding Lights", "The Weeknd", ""),
            45 + 35 + 10
        );
        assert_eq!(window_track_score("", "Song", "Artist", "Album"), 0);
        assert_eq!(window_track_score("unrelated", "Song", "Artist", "Album"), 0);
    }

    #[test]
    fn markers_distinguish_music_and_video_pages() {
        assert!(has_platform_marker("Яндекс Музыка — Google Chrome"));
        assert!(has_platform_marker("JesusAVGN Stream - Watch Live on Kick"));
        assert!(!has_platform_marker("Google Chrome"));
        assert!(is_video_browser_context("https://hd.kinopoisk.ru/"));
        assert!(!is_music_browser_context("https://hd.kinopoisk.ru/"));
        assert!(is_music_browser_context("https://music.yandex.ru/home"));
        assert!(!is_video_browser_context("https://music.yandex.ru/home"));
    }

    fn visible(handle: i64, title: &str) -> WindowInfo {
        WindowInfo {
            handle,
            title: title.to_string(),
            class_name: "Chrome_WidgetWin_1".to_string(),
            process: "chrome".to_string(),
            foreground: false,
        }
    }

    #[test]
    fn track_window_title_prefers_best_scoring_platform_window() {
        let windows = vec![
            visible(1, "Яндекс Музыка — Google Chrome"),
            visible(2, "ДИНАСТИЯ by VILLIAN, madk1d | SoundCloud"),
            visible(3, "Unrelated page"),
        ];
        assert_eq!(
            track_window_title("ДИНАСТИЯ", "wo", "", &windows, &[]),
            "ДИНАСТИЯ by VILLIAN, madk1d | SoundCloud"
        );
    }

    #[test]
    fn track_window_title_returns_empty_for_ambiguous_providers() {
        let windows = vec![
            visible(1, "похожи — Яндекс Музыка"),
            visible(2, "похожи — Кинопоиск"),
        ];
        assert_eq!(track_window_title("похожи", "whylo", "", &windows, &[]), "");
    }

    #[test]
    fn browser_context_uses_matching_tab() {
        let windows = vec![window(
            1,
            "Яндекс Музыка — Google Chrome",
            "https://music.yandex.ru/home",
            &[
                "ДИНАСТИЯ by VILLIAN, madk1d | SoundCloud",
                "JesusAVGN Stream - Watch Live on Kick",
                "Яндекс Музыка — собираем музыку и подкасты для вас",
                "никогда о прошлом — Яндекс Музыка",
            ],
        )];
        assert_eq!(
            platform_from_source(
                "chrome.exe",
                &browser_context_for_track("ДИНАСТИЯ", "wo", "", false, &windows, 0, None)
            ),
            Some(Platform::SoundCloud)
        );
        assert_eq!(
            platform_from_source(
                "chrome.exe",
                &format!(
                    "{} {} {}",
                    browser_context_for_track(
                        "JesusAVGN Stream - Watch Live on Kick",
                        "",
                        "",
                        false,
                        &windows,
                        0,
                        None
                    ),
                    "JesusAVGN Stream - Watch Live on Kick",
                    ""
                )
            ),
            Some(Platform::Kick)
        );
    }

    #[test]
    fn preferred_window_must_match_or_be_a_compatible_provider() {
        let windows = vec![
            window(
                1,
                "Яндекс Музыка — Google Chrome",
                "https://music.yandex.ru/",
                &[],
            ),
            window(2, "Кинопоиск — Google Chrome", "https://hd.kinopoisk.ru/", &[]),
        ];
        let music = browser_context_for_track("свали", "kochneva", "свали", true, &windows, 1, None);
        assert_eq!(platform_from_source("chrome.exe", &music), Some(Platform::Yandex));
        // A focused video site must not relabel a music session.
        let video = browser_context_for_track("свали", "kochneva", "свали", true, &windows, 2, None);
        assert!(video.is_empty());
    }

    #[test]
    fn cached_context_survives_unrelated_focus() {
        let windows = vec![window(1, "Google Chrome", "", &["Some other tab"])];
        let cached = "https://soundcloud.com/wwoowwoo/villian VILLIAN, madk1d";
        assert_eq!(
            browser_context_for_track("Some other tab", "", "", true, &windows, 1, Some(cached)),
            cached
        );
    }

    #[test]
    fn selected_kick_tab_beats_twitch_title_in_neighbouring_tab() {
        let windows = vec![window(
            1,
            "Google Chrome",
            "",
            &[
                "JesusAVGN Stream - Watch Live on Kick",
                "JesusAVGN Stream - Watch Live on Twitch",
            ],
        )];
        let context = browser_context_for_track(
            "JesusAVGN Stream - Watch Live on Kick",
            "",
            "",
            true,
            &windows,
            1,
            None,
        );
        assert_eq!(platform_from_source("chrome.exe", &context), Some(Platform::Kick));
    }

    #[test]
    fn multi_window_preferred_browser_correlation_keeps_yandex() {
        let windows = vec![
            window(
                1,
                "Яндекс Музыка — похожи — Google Chrome",
                "https://music.yandex.ru/home",
                &["похожи"],
            ),
            window(2, "Кинопоиск — похожи", "https://hd.kinopoisk.ru/", &["похожи"]),
        ];
        let context = browser_context_for_track("похожи", "whylo", "", true, &windows, 1, None);
        assert_eq!(
            platform_from_source("chrome.exe", &context),
            Some(Platform::Yandex)
        );
    }

    #[test]
    fn no_windows_means_no_context() {
        assert_eq!(
            browser_context_for_track("Song", "Artist", "", true, &[], 0, None),
            ""
        );
    }
}
