//! Интеграционные тесты паритета: кейсы `--self-test` и `test-platforms.cjs`
//! плюс таблица реальных треков по платформам.

use actify_rs::browser::classify::{browser_platform_hint, infer_browser_video_platform};
use actify_rs::detect::{normalize_browser_url, platform_from_source};
use actify_rs::ide::{development_platform_for_process, is_development_process, parse_development_title};
use actify_rs::links::{is_platform_source_url, live_platform_url, search_url};
use actify_rs::model::MediaKind;
use actify_rs::platform::{Locale, PLATFORMS, Platform};

/// `media-bridge/Program.cs --self-test`, с исправленными UTF-8-литералами.
#[test]
fn legacy_bridge_self_test_cases_pass() {
    let cases: [(&str, &str, Platform); 23] = [
        (
            "chrome.exe",
            "track — SoundCloud soundcloud.com",
            Platform::SoundCloud,
        ),
        ("chrome.exe", "open.spotify.com", Platform::Spotify),
        ("chrome.exe", "music.apple.com", Platform::Apple),
        ("chrome.exe", "music.youtube.com", Platform::YouTubeMusic),
        ("chrome.exe", "www.youtube.com/watch?v=test", Platform::YouTube),
        ("chrome.exe", "music.yandex.ru", Platform::Yandex),
        ("chrome.exe", "vkvideo.ru", Platform::VkVideo),
        (
            "chrome.exe",
            "VK Видео — смотреть онлайн бесплатно",
            Platform::VkVideo,
        ),
        ("chrome.exe", "vk.com/audio", Platform::VkMusic),
        ("chrome.exe", "music.amazon.com", Platform::AmazonMusic),
        ("chrome.exe", "deezer.com", Platform::Deezer),
        ("chrome.exe", "tidal.com", Platform::Tidal),
        ("chrome.exe", "zvuk.com", Platform::SberZvuk),
        ("chrome.exe", "twitch.tv", Platform::Twitch),
        ("chrome.exe", "kick.com", Platform::Kick),
        ("chrome.exe", "rutube.ru", Platform::Rutube),
        (
            "chrome.exe",
            "Чистота понимания LIVE - смотреть видео онлайн на RUTUBE",
            Platform::Rutube,
        ),
        ("chrome.exe", "disneyplus.com", Platform::DisneyPlus),
        ("chrome.exe", "netflix.com", Platform::Netflix),
        ("chrome.exe", "kinopoisk.ru", Platform::Kinopoisk),
        (
            "chrome.exe",
            "Коп-звезда (2026) смотреть сериал онлайн — Кинопоиск",
            Platform::Kinopoisk,
        ),
        ("chrome.exe", "unknown.example", Platform::Browser),
        (
            "AppleMusic.exe",
            "Kinopoisk - unrelated foreground window",
            Platform::Apple,
        ),
    ];
    for (source, context, expected) in cases {
        assert_eq!(
            platform_from_source(source, context),
            Some(expected),
            "source={source} context={context}"
        );
    }
    // Отдельный кейс legacy с битым ожиданием: исправлен на Яндекс Музыку.
    assert_eq!(
        platform_from_source("YandexMusic", "Kick - unrelated foreground window"),
        Some(Platform::Yandex)
    );
    assert_eq!(Platform::Yandex.display_name(Locale::Ru), "Яндекс Музыка");
    assert_eq!(Platform::Browser.display_name(Locale::Ru), "Браузер");
    assert_eq!(Platform::SberZvuk.display_name(Locale::Ru), "Сбер Звук");
}

/// `scripts/test-platforms.cjs`: URL-first подсказки браузера.
#[test]
fn url_first_browser_hints_pass() {
    let cases = [
        (
            "https://kick.com/jesusavgn",
            "JesusAVGN Stream - Watch Live on Twitch",
            Platform::Kick,
        ),
        (
            "https://soundcloud.com/wwoowwoo/villian",
            "VILLIAN, madk1d",
            Platform::SoundCloud,
        ),
        (
            "https://music.yandex.ru/album/1/track/2",
            "Kinopoisk - похожи",
            Platform::Yandex,
        ),
        (
            "https://music.youtube.com/watch?v=1",
            "YouTube",
            Platform::YouTubeMusic,
        ),
    ];
    for (url, context, expected) in cases {
        assert_eq!(
            browser_platform_hint(Some(url), None, Some(context)),
            Some(expected),
            "url={url}"
        );
        // URL авторитетнее текста заголовка и в общем детекте.
        assert_eq!(
            platform_from_source("chrome.exe", &format!("{url} {context}")),
            Some(expected),
            "detect url={url}"
        );
    }
    assert_eq!(
        infer_browser_video_platform("JesusAVGN Stream - Watch Live on Kick", "", None),
        Some(Platform::Kick)
    );
}

/// 27 платформ из `test-platforms.cjs` с Client ID и именем.
#[test]
fn test_platforms_catalog_entries_exist() {
    let catalog: [(&str, &str); 27] = [
        ("Visual Studio Code", "1534356089376739398"),
        ("IntelliJ IDEA", "1534356089376739398"),
        ("PyCharm", "1534356089376739398"),
        ("WebStorm", "1534356089376739398"),
        ("RustRover", "1534356089376739398"),
        ("CLion", "1534356089376739398"),
        ("GoLand", "1534356089376739398"),
        ("PhpStorm", "1534356089376739398"),
        ("Rider", "1534356089376739398"),
        ("RubyMine", "1534356089376739398"),
        ("DataGrip", "1534356089376739398"),
        ("Android Studio", "1534356089376739398"),
        ("Яндекс Музыка", "1534005166599176202"),
        ("SoundCloud", "1534006054495453226"),
        ("VK Видео", "1534280780367397035"),
        ("VK Музыка", "1534281158697943160"),
        ("Amazon Music", "1534282411368644638"),
        ("Deezer", "1534282613286502541"),
        ("Tidal", "1534282981097865237"),
        ("Сбер Звук", "1534283419209437224"),
        ("Spotify", "1534303995655622867"),
        ("Twitch", "1534302014228529283"),
        ("Kick", "1534302251844108328"),
        ("Rutube", "1534303756521443521"),
        ("Disney+", "1534304325570924564"),
        ("Netflix", "1534304578919469116"),
        ("Кинопоиск", "1534304758175891737"),
    ];
    for (name, client_id) in catalog {
        let platform = Platform::from_legacy_name(name)
            .unwrap_or_else(|| panic!("{name} отсутствует в каталоге платформ"));
        assert_eq!(platform.display_name(Locale::Ru), name);
        assert_eq!(platform.client_id(), client_id, "{name}");
    }
    assert_eq!(Platform::from_legacy_name("Медиаплеер"), None);
}

struct RealTrack {
    platform: Platform,
    source: &'static str,
    title: &'static str,
    artist: &'static str,
    url: &'static str,
    kind: MediaKind,
}

const REAL_TRACKS: [RealTrack; 19] = [
    RealTrack {
        platform: Platform::Yandex,
        source: "YandexMusic",
        title: "ДИНАСТИЯ",
        artist: "madk1d",
        url: "https://music.yandex.ru/album/1/track/2",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::Apple,
        source: "AppleMusic.exe",
        title: "Blinding Lights",
        artist: "The Weeknd",
        url: "https://music.apple.com/ru/album/blinding-lights/1499378108?i=1499378615",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::SoundCloud,
        source: "Chrome",
        title: "VILLIAN",
        artist: "madk1d",
        url: "https://soundcloud.com/wwoowwoo/villian",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::YouTubeMusic,
        source: "Chrome",
        title: "Luther",
        artist: "Kendrick Lamar",
        url: "https://music.youtube.com/watch?v=1",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::YouTube,
        source: "Chrome",
        title: "Never Gonna Give You Up",
        artist: "Rick Astley",
        url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        kind: MediaKind::Video,
    },
    RealTrack {
        platform: Platform::VkVideo,
        source: "Chrome",
        title: "Чистота понимания",
        artist: "",
        url: "https://vkvideo.ru/video-123",
        kind: MediaKind::Video,
    },
    RealTrack {
        platform: Platform::VkMusic,
        source: "Chrome",
        title: "Плачу на техно",
        artist: "Cream Soda",
        url: "https://vk.com/audio?q=creamsoda",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::AmazonMusic,
        source: "Chrome",
        title: "Save Your Tears",
        artist: "The Weeknd",
        url: "https://music.amazon.com/tracks/1",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::Deezer,
        source: "Chrome",
        title: "Instant Crush",
        artist: "Daft Punk",
        url: "https://www.deezer.com/track/1",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::Tidal,
        source: "Chrome",
        title: "Blinding Lights",
        artist: "The Weeknd",
        url: "https://tidal.com/browse/track/1",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::SberZvuk,
        source: "Zvuk",
        title: "Плачу на техно",
        artist: "Cream Soda",
        url: "https://zvuk.com/track/1",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::Spotify,
        source: "Spotify.exe",
        title: "Blinding Lights",
        artist: "The Weeknd",
        url: "https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b",
        kind: MediaKind::Music,
    },
    RealTrack {
        platform: Platform::Rutube,
        source: "Chrome",
        title: "Чистота понимания LIVE",
        artist: "",
        url: "https://rutube.ru/video/abc/",
        kind: MediaKind::Video,
    },
    RealTrack {
        platform: Platform::DisneyPlus,
        source: "Chrome",
        title: "The Mandalorian",
        artist: "",
        url: "https://www.disneyplus.com/series/the-mandalorian/1",
        kind: MediaKind::Video,
    },
    RealTrack {
        platform: Platform::Netflix,
        source: "Chrome",
        title: "Stranger Things",
        artist: "",
        url: "https://www.netflix.com/watch/80057281",
        kind: MediaKind::Video,
    },
    RealTrack {
        platform: Platform::Kinopoisk,
        source: "Chrome",
        title: "Коп-звезда",
        artist: "",
        url: "https://www.kinopoisk.ru/series/123/",
        kind: MediaKind::Video,
    },
    RealTrack {
        platform: Platform::Twitch,
        source: "Chrome",
        title: "grp",
        artist: "grp",
        url: "https://www.twitch.tv/grp",
        kind: MediaKind::Live,
    },
    RealTrack {
        platform: Platform::Kick,
        source: "Chrome",
        title: "JesusAVGN Stream - Watch Live on Kick",
        artist: "",
        url: "https://kick.com/jesusavgn",
        kind: MediaKind::Live,
    },
    RealTrack {
        platform: Platform::Browser,
        source: "Chrome",
        title: "Example page",
        artist: "",
        url: "https://example.com/page",
        kind: MediaKind::Music,
    },
];

#[test]
fn real_tracks_resolve_platform_kind_url_and_search() {
    for track in REAL_TRACKS {
        let window_title = format!("{} {}", track.url, track.title);
        assert_eq!(
            platform_from_source(track.source, &window_title),
            Some(track.platform),
            "detect failed for {} ({})",
            track.platform.key(),
            track.url
        );
        assert_eq!(
            browser_platform_hint(Some(track.url), None, Some(track.title)),
            Some(track.platform),
            "hint failed for {} ({})",
            track.platform.key(),
            track.url
        );
        assert_eq!(track.platform.kind(), track.kind, "{}", track.platform.key());
        let search = search_url(track.platform, &format!("{} {}", track.title, track.artist));
        let search = search.unwrap_or_else(|| panic!("{} has no search url", track.platform.key()));
        assert!(search.starts_with("https://"), "{}", track.platform.key());
        let provider_url = if track.platform == Platform::Browser {
            true
        } else {
            is_platform_source_url(track.platform, track.url)
        };
        assert!(provider_url, "{} rejects its own URL", track.platform.key());
    }
}

#[test]
fn live_platforms_expose_real_channel_urls() {
    assert_eq!(
        live_platform_url(Platform::Kick, "JesusAVGN Stream - Watch Live on Kick", ""),
        Some("https://kick.com/JesusAVGN".to_string())
    );
    assert_eq!(
        live_platform_url(Platform::Twitch, "Stream", "grp"),
        Some("https://www.twitch.tv/grp".to_string())
    );
    // Twitch-ссылка не должна переопределять Kick-страницу: hint URL-first.
    assert_eq!(
        browser_platform_hint(
            Some("https://kick.com/jesusavgn"),
            None,
            Some("JesusAVGN Stream - Watch Live on Twitch")
        ),
        Some(Platform::Kick)
    );
}

#[test]
fn ide_tracks_cover_all_twelve_processes() {
    let cases = [
        (
            "Code",
            "main.ts — Actify - Visual Studio Code",
            Platform::VsCode,
            "main.ts",
            "Actify",
        ),
        (
            "idea64",
            "Main.kt – Actify – IntelliJ IDEA",
            Platform::IntelliJ,
            "Main.kt",
            "Actify",
        ),
        (
            "pycharm64",
            "train.py – ml – PyCharm",
            Platform::PyCharm,
            "train.py",
            "ml",
        ),
        (
            "webstorm",
            "app.tsx – web – WebStorm",
            Platform::WebStorm,
            "app.tsx",
            "web",
        ),
        (
            "rustrover64",
            "lib.rs – Actify-rs – RustRover",
            Platform::RustRover,
            "lib.rs",
            "Actify-rs",
        ),
        (
            "clion64",
            "main.cpp – core – CLion",
            Platform::Clion,
            "main.cpp",
            "core",
        ),
        (
            "goland64",
            "main.go – svc – GoLand",
            Platform::GoLand,
            "main.go",
            "svc",
        ),
        (
            "phpstorm64",
            "index.php – site – PhpStorm",
            Platform::PhpStorm,
            "index.php",
            "site",
        ),
        (
            "rider64",
            "Program.cs – api – Rider",
            Platform::Rider,
            "Program.cs",
            "api",
        ),
        (
            "rubymine64",
            "app.rb – web – RubyMine",
            Platform::RubyMine,
            "app.rb",
            "web",
        ),
        (
            "datagrip64",
            "query.sql – db – DataGrip",
            Platform::DataGrip,
            "query.sql",
            "db",
        ),
        (
            "studio64",
            "MainActivity.kt – AndroidApp – Android Studio",
            Platform::AndroidStudio,
            "MainActivity.kt",
            "AndroidApp",
        ),
    ];
    for (process, title, platform, file, project) in cases {
        assert!(is_development_process(process), "{process}");
        assert_eq!(
            development_platform_for_process(process),
            Some(platform),
            "{process}"
        );
        let parsed = parse_development_title(process, title);
        assert_eq!(parsed.file, file, "{title}");
        assert_eq!(parsed.project, project, "{title}");
        assert_eq!(platform.kind(), MediaKind::Development);
        assert!(platform.is_development());
    }
}

#[test]
fn all_thirty_one_platforms_have_stable_ui_metadata() {
    assert_eq!(PLATFORMS.len(), 31);
    for entry in PLATFORMS {
        assert!(!entry.ru_name.is_empty(), "{}", entry.key);
        assert!(!entry.en_name.is_empty(), "{}", entry.key);
        assert_eq!(entry.platform.display_name(Locale::Ru), entry.ru_name);
        assert_eq!(entry.platform.display_name(Locale::En), entry.en_name);
        assert_eq!(entry.platform.key(), entry.key);
        assert_eq!(Platform::from_key(entry.key), Some(entry.platform));
        if entry.kind == MediaKind::Development {
            assert!(
                entry.home_url.is_some_and(|url| url.starts_with("https://")),
                "{}",
                entry.key
            );
            assert!(search_url(entry.platform, "x").is_none());
        } else {
            assert!(search_url(entry.platform, "x").is_some(), "{}", entry.key);
        }
    }
}

#[test]
fn browser_url_normalization_covers_self_test_inputs() {
    for value in [
        "vkvideo.ru/video-123",
        "rutube.ru/video/abc/",
        "kick.com/channel",
        "soundcloud.com/artist/track",
    ] {
        assert!(normalize_browser_url(value).is_some(), "{value}");
    }
    assert_eq!(
        normalize_browser_url("https://kick.com/jesusavgn").as_deref(),
        Some("https://kick.com/jesusavgn")
    );
}
