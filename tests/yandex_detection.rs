//! Регресс-тесты бага «Яндекс Музыка (desktop) определяется как Браузер».
//!
//! Проверяются три сценария: desktop-плеер Яндекса (AUMID), та же музыка в
//! браузере (URL/заголовок) и обычный Chrome, который не должен превращаться в
//! Яндекс Музыку из-за подстроки `yandex` в URL или заголовке.

use std::time::Instant;

use actify_rs::config::Config;
use actify_rs::detect::{DetectionStep, SourceKind, detect_platform, platform_from_source};
use actify_rs::metadata::providers::yandex_cover_url;
use actify_rs::model::{MediaSnapshot, Track};
use actify_rs::platform::{Platform, is_browser_source, is_yandex_music_player};
use actify_rs::resolver::{Decision, Resolver};
use actify_rs::windows::smtc::source_group;

const DESKTOP_SOURCES: [&str; 7] = [
    "YandexMusic",
    "YandexMusic.exe",
    "Yandex.Music",
    "Yandex Music",
    "ru.yandex.desktop.music",
    "ru.yandex.desktop.music_1!App",
    "YandexDesktopMusic",
];

fn yandex_track(source: &str) -> Track {
    Track {
        title: "ДИНАСТИЯ".to_string(),
        artist: "madk1d".to_string(),
        album: Some("ДИНАСТИЯ".to_string()),
        platform: Platform::Yandex,
        kind: Platform::Yandex.kind(),
        source: source.to_string(),
        source_group: Some(source_group(source, Platform::Yandex)),
        session_key: format!("{source}\u{0}ДИНАСТИЯ\u{0}madk1d\u{0}ДИНАСТИЯ\u{0}194000"),
        source_url: None,
        site: None,
        source_context: None,
        artwork_url: None,
        position_ms: 0,
        duration_ms: 194_000,
        paused: false,
        foreground: false,
        live: false,
    }
}

#[test]
fn desktop_yandex_music_is_never_a_browser() {
    for source in DESKTOP_SOURCES {
        let detection = detect_platform(source, "");
        assert_eq!(
            detection.platform,
            Some(Platform::Yandex),
            "{source} must be Yandex Music, trace={detection:?}"
        );
        assert_eq!(detection.step, DetectionStep::Aumid, "{source}");
        assert_eq!(detection.source_kind, SourceKind::Desktop, "{source}");
        assert!(is_yandex_music_player(source), "{source}");
        assert!(!is_browser_source(source), "{source}");
        assert_eq!(
            source_group(source, Platform::Yandex),
            source,
            "desktop session must not be grouped as browser"
        );
    }
}

#[test]
fn desktop_yandex_music_gets_artwork_for_discord() {
    let art = yandex_cover_url("avatars.yandex.net/get-music-content/1/%%")
        .expect("Yandex coverUri must normalize to HTTPS");
    assert_eq!(art, "https://avatars.yandex.net/get-music-content/1/600x600");

    let track = yandex_track("YandexMusic.exe");
    let snapshot = MediaSnapshot {
        tracks: vec![track.clone()],
        primary: Some(track),
        captured_at_ms: 0,
        captured_at: Instant::now(),
    };
    let config = Config::default();
    let mut resolver = Resolver::new();
    assert_eq!(
        resolver.on_snapshot(&snapshot, &config, Instant::now(), 1),
        Decision::Publish
    );

    // Провайдерный резолвер отдаёт обложку и ссылку; без этого шага Discord
    // публиковал трек без `assets.large_image`.
    resolver.apply_enrichment(
        Some(art.clone()),
        Some("https://music.yandex.ru/album/1/track/2".to_string()),
        Some("ДИНАСТИЯ".to_string()),
    );
    let verdict = resolver.verdict(&config).expect("verdict");
    assert_eq!(verdict.artwork.as_deref(), Some(art.as_str()));
    assert_eq!(
        verdict.url.as_deref(),
        Some("https://music.yandex.ru/album/1/track/2")
    );
    assert_eq!(verdict.track.platform, Platform::Yandex);
    assert_eq!(
        verdict.publishable_track().artwork_url.as_deref(),
        Some(art.as_str())
    );
}

#[test]
fn yandex_music_in_a_browser_is_yandex_music_not_generic_browser() {
    for (source, title) in [
        (
            "chrome.exe",
            "https://music.yandex.ru/album/1/track/2 ДИНАСТИЯ — Яндекс Музыка",
        ),
        ("YandexBrowser", "https://music.yandex.ru/home"),
        ("firefox.exe", "Яндекс Музыка — собираем музыку и подкасты"),
        ("msedge.exe", "https://music.yandex.ru/album/1 Kinopoisk - похожи"),
    ] {
        assert_eq!(
            platform_from_source(source, title),
            Some(Platform::Yandex),
            "source={source} title={title}"
        );
    }
    assert_eq!(source_group("YandexBrowser", Platform::Yandex), "browser:yandex");
    assert!(is_browser_source("YandexBrowser"));
    assert!(!is_yandex_music_player("YandexBrowser"));
}

#[test]
fn ordinary_chrome_stays_a_browser() {
    for title in [
        "https://example.com/page",
        "https://github.com/DarkPlayOff/YandexMusicExtMod Yandex Music - mod",
        "https://www.google.com/search?q=yandex+music",
        "New Tab",
    ] {
        assert_eq!(
            platform_from_source("chrome.exe", title),
            Some(Platform::Browser),
            "title={title}"
        );
    }
    let detection = detect_platform("chrome.exe", "https://example.com/page");
    assert_eq!(detection.platform, Some(Platform::Browser));
    assert_eq!(detection.step, DetectionStep::GenericUrlBrowser);
    assert_eq!(detection.source_kind, SourceKind::Browser);
}

#[test]
fn desktop_player_wins_over_an_unrelated_foreground_url() {
    let detection = detect_platform("YandexMusic", "https://example.com/unrelated — Chrome");
    assert_eq!(detection.platform, Some(Platform::Yandex));
    assert_eq!(detection.step, DetectionStep::Aumid);
    assert_eq!(detection.source_kind, SourceKind::Desktop);
}
