use serde::{Deserialize, Serialize};

use crate::model::MediaKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Platform {
    #[serde(rename = "browser")]
    Browser,
    #[serde(rename = "yandex")]
    Yandex,
    #[serde(rename = "apple")]
    Apple,
    #[serde(rename = "soundcloud")]
    SoundCloud,
    #[serde(rename = "youtube")]
    YouTubeMusic,
    #[serde(rename = "youtube-video")]
    YouTube,
    #[serde(rename = "vk-video")]
    VkVideo,
    #[serde(rename = "vk-music")]
    VkMusic,
    #[serde(rename = "amazon-music")]
    AmazonMusic,
    #[serde(rename = "deezer")]
    Deezer,
    #[serde(rename = "tidal")]
    Tidal,
    #[serde(rename = "sber-zvuk")]
    SberZvuk,
    #[serde(rename = "spotify")]
    Spotify,
    #[serde(rename = "rutube")]
    Rutube,
    #[serde(rename = "disney-plus")]
    DisneyPlus,
    #[serde(rename = "netflix")]
    Netflix,
    #[serde(rename = "kinopoisk")]
    Kinopoisk,
    #[serde(rename = "twitch")]
    Twitch,
    #[serde(rename = "kick")]
    Kick,
    #[serde(rename = "vscode")]
    VsCode,
    #[serde(rename = "intellij")]
    IntelliJ,
    #[serde(rename = "pycharm")]
    PyCharm,
    #[serde(rename = "webstorm")]
    WebStorm,
    #[serde(rename = "rustrover")]
    RustRover,
    #[serde(rename = "clion")]
    Clion,
    #[serde(rename = "goland")]
    GoLand,
    #[serde(rename = "phpstorm")]
    PhpStorm,
    #[serde(rename = "rider")]
    Rider,
    #[serde(rename = "rubymine")]
    RubyMine,
    #[serde(rename = "datagrip")]
    DataGrip,
    #[serde(rename = "android-studio")]
    AndroidStudio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Ru,
    En,
}

#[derive(Debug, Clone, Copy)]
pub struct PlatformMeta {
    pub platform: Platform,
    pub key: &'static str,
    pub ru_name: &'static str,
    pub en_name: &'static str,
    pub client_id: &'static str,
    pub home_url: Option<&'static str>,
    pub kind: MediaKind,
}

const BROWSER_CLIENT_ID: &str = "1534004712423030904";
const DEVELOPMENT_CLIENT_ID: &str = "1534356089376739398";

pub const PLATFORMS: [PlatformMeta; 31] = [
    PlatformMeta {
        platform: Platform::Browser,
        key: "browser",
        ru_name: "Браузер",
        en_name: "Browser",
        client_id: BROWSER_CLIENT_ID,
        home_url: None,
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::Yandex,
        key: "yandex",
        ru_name: "Яндекс Музыка",
        en_name: "Yandex Music",
        client_id: "1534005166599176202",
        home_url: Some("https://music.yandex.ru/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::Apple,
        key: "apple",
        ru_name: "Apple Music",
        en_name: "Apple Music",
        client_id: "1534005775993798817",
        home_url: Some("https://music.apple.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::SoundCloud,
        key: "soundcloud",
        ru_name: "SoundCloud",
        en_name: "SoundCloud",
        client_id: "1534006054495453226",
        home_url: Some("https://soundcloud.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::YouTubeMusic,
        key: "youtube",
        ru_name: "YouTube Music",
        en_name: "YouTube Music",
        client_id: "1534006353062924330",
        home_url: Some("https://music.youtube.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::YouTube,
        key: "youtube-video",
        ru_name: "YouTube",
        en_name: "YouTube",
        client_id: "1534046787969486918",
        home_url: Some("https://www.youtube.com/"),
        kind: MediaKind::Video,
    },
    PlatformMeta {
        platform: Platform::VkVideo,
        key: "vk-video",
        ru_name: "VK Видео",
        en_name: "VK Video",
        client_id: "1534280780367397035",
        home_url: Some("https://vkvideo.ru/"),
        kind: MediaKind::Video,
    },
    PlatformMeta {
        platform: Platform::VkMusic,
        key: "vk-music",
        ru_name: "VK Музыка",
        en_name: "VK Music",
        client_id: "1534281158697943160",
        home_url: Some("https://vk.com/music"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::AmazonMusic,
        key: "amazon-music",
        ru_name: "Amazon Music",
        en_name: "Amazon Music",
        client_id: "1534282411368644638",
        home_url: Some("https://music.amazon.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::Deezer,
        key: "deezer",
        ru_name: "Deezer",
        en_name: "Deezer",
        client_id: "1534282613286502541",
        home_url: Some("https://www.deezer.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::Tidal,
        key: "tidal",
        ru_name: "Tidal",
        en_name: "Tidal",
        client_id: "1534282981097865237",
        home_url: Some("https://tidal.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::SberZvuk,
        key: "sber-zvuk",
        ru_name: "Сбер Звук",
        en_name: "Sber Zvuk",
        client_id: "1534283419209437224",
        home_url: Some("https://zvuk.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::Spotify,
        key: "spotify",
        ru_name: "Spotify",
        en_name: "Spotify",
        client_id: "1534303995655622867",
        home_url: Some("https://open.spotify.com/"),
        kind: MediaKind::Music,
    },
    PlatformMeta {
        platform: Platform::Rutube,
        key: "rutube",
        ru_name: "Rutube",
        en_name: "Rutube",
        client_id: "1534303756521443521",
        home_url: Some("https://rutube.ru/"),
        kind: MediaKind::Video,
    },
    PlatformMeta {
        platform: Platform::DisneyPlus,
        key: "disney-plus",
        ru_name: "Disney+",
        en_name: "Disney+",
        client_id: "1534304325570924564",
        home_url: Some("https://www.disneyplus.com/"),
        kind: MediaKind::Video,
    },
    PlatformMeta {
        platform: Platform::Netflix,
        key: "netflix",
        ru_name: "Netflix",
        en_name: "Netflix",
        client_id: "1534304578919469116",
        home_url: Some("https://www.netflix.com/"),
        kind: MediaKind::Video,
    },
    PlatformMeta {
        platform: Platform::Kinopoisk,
        key: "kinopoisk",
        ru_name: "Кинопоиск",
        en_name: "Kinopoisk",
        client_id: "1534304758175891737",
        home_url: Some("https://www.kinopoisk.ru/"),
        kind: MediaKind::Video,
    },
    PlatformMeta {
        platform: Platform::Twitch,
        key: "twitch",
        ru_name: "Twitch",
        en_name: "Twitch",
        client_id: "1534302014228529283",
        home_url: Some("https://www.twitch.tv/"),
        kind: MediaKind::Live,
    },
    PlatformMeta {
        platform: Platform::Kick,
        key: "kick",
        ru_name: "Kick",
        en_name: "Kick",
        client_id: "1534302251844108328",
        home_url: Some("https://kick.com/"),
        kind: MediaKind::Live,
    },
    PlatformMeta {
        platform: Platform::VsCode,
        key: "vscode",
        ru_name: "Visual Studio Code",
        en_name: "Visual Studio Code",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://code.visualstudio.com/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::IntelliJ,
        key: "intellij",
        ru_name: "IntelliJ IDEA",
        en_name: "IntelliJ IDEA",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/idea/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::PyCharm,
        key: "pycharm",
        ru_name: "PyCharm",
        en_name: "PyCharm",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/pycharm/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::WebStorm,
        key: "webstorm",
        ru_name: "WebStorm",
        en_name: "WebStorm",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/webstorm/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::RustRover,
        key: "rustrover",
        ru_name: "RustRover",
        en_name: "RustRover",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/rust/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::Clion,
        key: "clion",
        ru_name: "CLion",
        en_name: "CLion",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/clion/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::GoLand,
        key: "goland",
        ru_name: "GoLand",
        en_name: "GoLand",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/go/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::PhpStorm,
        key: "phpstorm",
        ru_name: "PhpStorm",
        en_name: "PhpStorm",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/phpstorm/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::Rider,
        key: "rider",
        ru_name: "Rider",
        en_name: "Rider",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/rider/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::RubyMine,
        key: "rubymine",
        ru_name: "RubyMine",
        en_name: "RubyMine",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/ruby/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::DataGrip,
        key: "datagrip",
        ru_name: "DataGrip",
        en_name: "DataGrip",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://www.jetbrains.com/datagrip/"),
        kind: MediaKind::Development,
    },
    PlatformMeta {
        platform: Platform::AndroidStudio,
        key: "android-studio",
        ru_name: "Android Studio",
        en_name: "Android Studio",
        client_id: DEVELOPMENT_CLIENT_ID,
        home_url: Some("https://developer.android.com/studio"),
        kind: MediaKind::Development,
    },
];

/// Маркеры процесса/AUMID браузера.
///
/// Голый `yandex` намеренно отсутствует: он содержится в AUMID Яндекс Музыки
/// (`YandexMusic`, `ru.yandex.desktop.music`), из-за чего desktop-плеер
/// ошибочно попадал в группу «Браузер». Браузер Яндекса определяется только
/// по `YandexBrowser` / `Yandex Browser`.
const BROWSER_MARKERS: [&str; 11] = [
    "chrome",
    "msedge",
    "microsoftedge",
    "microsoft edge",
    "firefox",
    "opera",
    "brave",
    "vivaldi",
    "yandexbrowser",
    "yandex browser",
    "browser.exe",
];

/// AUMID/процессы desktop-плеера Яндекс Музыки.
pub const YANDEX_MUSIC_MARKERS: [&str; 6] = [
    "yandexmusic",
    "yandex.music",
    "yandex music",
    "yandex.desktop.music",
    "yandexdesktopmusic",
    "music.yandex.desktop",
];

impl Platform {
    pub fn meta(self) -> &'static PlatformMeta {
        PLATFORMS
            .iter()
            .find(|entry| entry.platform == self)
            .expect("every platform variant is present in PLATFORMS")
    }

    pub fn key(self) -> &'static str {
        self.meta().key
    }

    pub fn canonical_name(self) -> &'static str {
        self.meta().ru_name
    }

    pub fn display_name(self, locale: Locale) -> &'static str {
        match locale {
            Locale::Ru => self.meta().ru_name,
            Locale::En => self.meta().en_name,
        }
    }

    pub fn client_id(self) -> &'static str {
        self.meta().client_id
    }

    pub fn home_url(self) -> Option<&'static str> {
        self.meta().home_url
    }

    pub fn kind(self) -> MediaKind {
        self.meta().kind
    }

    pub fn is_video(self) -> bool {
        self.kind().is_visual()
    }

    pub fn is_live(self) -> bool {
        self.kind().is_live()
    }

    pub fn is_development(self) -> bool {
        self.kind().is_development()
    }

    pub fn is_browser(self) -> bool {
        self == Self::Browser
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let wanted = key.trim();
        PLATFORMS
            .iter()
            .find(|entry| entry.key.eq_ignore_ascii_case(wanted))
            .map(|entry| entry.platform)
    }

    pub fn from_key_exact(key: &str) -> Option<Self> {
        let wanted = key.trim();
        PLATFORMS
            .iter()
            .find(|entry| entry.key == wanted)
            .map(|entry| entry.platform)
    }

    pub fn from_legacy_name(name: &str) -> Option<Self> {
        let wanted = name.trim();
        PLATFORMS
            .iter()
            .find(|entry| {
                entry.ru_name.eq_ignore_ascii_case(wanted) || entry.en_name.eq_ignore_ascii_case(wanted)
            })
            .map(|entry| entry.platform)
            .or_else(|| Self::from_key(wanted))
    }
}

/// Источник — desktop-плеер Яндекс Музыки (`YandexMusic.exe`,
/// `ru.yandex.desktop.music`), а не браузер.
pub fn is_yandex_music_player(source: &str) -> bool {
    let value = source.to_ascii_lowercase();
    YANDEX_MUSIC_MARKERS.iter().any(|marker| value.contains(marker))
}

pub fn is_browser_source(source: &str) -> bool {
    let value = source.to_ascii_lowercase();
    // Плеер Яндекса всегда важнее подстроки `yandex`.
    if is_yandex_music_player(&value) {
        return false;
    }
    BROWSER_MARKERS.iter().any(|marker| value.contains(marker))
}

pub fn detect_from_source(source: &str) -> Option<Platform> {
    let value = source.trim();
    if value.is_empty() {
        return None;
    }
    crate::detect::platform_from_source(value, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_platform_is_listed_exactly_once() {
        assert_eq!(PLATFORMS.len(), 31);
        let unique: BTreeSet<Platform> = PLATFORMS.iter().map(|entry| entry.platform).collect();
        assert_eq!(unique.len(), 31);
        let keys: BTreeSet<&str> = PLATFORMS.iter().map(|entry| entry.key).collect();
        assert_eq!(keys.len(), 31);
    }

    #[test]
    fn platform_groups_match_legacy_counts() {
        let count = |kind: MediaKind| PLATFORMS.iter().filter(|entry| entry.kind == kind).count();
        assert_eq!(count(MediaKind::Music), 11);
        assert_eq!(count(MediaKind::Video), 6);
        assert_eq!(count(MediaKind::Live), 2);
        assert_eq!(count(MediaKind::Development), 12);
        assert_eq!(
            PLATFORMS
                .iter()
                .filter(|entry| entry.platform.is_browser())
                .count(),
            1
        );
    }

    #[test]
    fn client_ids_are_valid_snowflakes() {
        for entry in PLATFORMS {
            assert_eq!(
                entry.client_id.len(),
                19,
                "{} has an unexpected client id",
                entry.key
            );
            assert!(
                entry.client_id.chars().all(|value| value.is_ascii_digit()),
                "{} contains a non-digit client id",
                entry.key
            );
        }
        assert_eq!(Platform::Browser.client_id(), BROWSER_CLIENT_ID);
        for entry in PLATFORMS
            .iter()
            .filter(|entry| entry.kind == MediaKind::Development)
        {
            assert_eq!(entry.client_id, DEVELOPMENT_CLIENT_ID);
        }
    }

    #[test]
    fn display_names_are_not_mojibake() {
        assert_eq!(Platform::Browser.canonical_name(), "Браузер");
        assert_eq!(Platform::Yandex.canonical_name(), "Яндекс Музыка");
        assert_eq!(Platform::SberZvuk.canonical_name(), "Сбер Звук");
        assert_eq!(Platform::Kinopoisk.canonical_name(), "Кинопоиск");
        assert_eq!(Platform::VkVideo.canonical_name(), "VK Видео");
        assert_eq!(Platform::VkMusic.canonical_name(), "VK Музыка");
        for entry in PLATFORMS {
            assert!(
                !entry.ru_name.contains('\u{0420}'),
                "{} looks double decoded",
                entry.key
            );
        }
    }
    #[test]
    fn every_platform_has_a_home_url_except_browser() {
        for entry in PLATFORMS {
            if entry.platform.is_browser() {
                assert!(entry.home_url.is_none());
            } else {
                let url = entry.home_url.expect("home url is required");
                assert!(url.starts_with("https://"), "{} must use https", entry.key);
            }
        }
    }

    #[test]
    fn key_and_legacy_name_lookups_roundtrip() {
        for entry in PLATFORMS {
            assert_eq!(Platform::from_key(entry.key), Some(entry.platform));
            assert_eq!(Platform::from_legacy_name(entry.ru_name), Some(entry.platform));
            assert_eq!(Platform::from_legacy_name(entry.en_name), Some(entry.platform));
        }
        assert_eq!(Platform::from_key("youtube-video"), Some(Platform::YouTube));
        assert_eq!(
            Platform::from_legacy_name("youtube-video"),
            Some(Platform::YouTube)
        );
        assert!(
            Platform::from_legacy_name(
                "\u{041C}\u{0435}\u{0434}\u{0438}\u{0430}\u{043F}\u{043B}\u{0435}\u{0435}\u{0440}"
            )
            .is_none()
        );
        assert_eq!(Platform::from_key("unknown"), None);
    }

    #[test]
    fn serde_uses_legacy_config_keys() {
        let json = serde_json::to_string(&Platform::YouTube).expect("serialize");
        assert_eq!(json, "\"youtube-video\"");
        let parsed: Platform = serde_json::from_str("\"sber-zvuk\"").expect("deserialize");
        assert_eq!(parsed, Platform::SberZvuk);
    }

    #[test]
    fn detects_desktop_players_from_aumid() {
        assert_eq!(
            detect_from_source("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            Some(Platform::Spotify)
        );
        assert_eq!(
            detect_from_source("YandexMusic\\YandexMusic.exe"),
            Some(Platform::Yandex)
        );
        assert_eq!(detect_from_source("AppleMusic.exe"), Some(Platform::Apple));
        assert_eq!(
            detect_from_source("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            None
        );
        assert_eq!(
            detect_from_source("SoundCloud\\SoundCloud.exe"),
            Some(Platform::SoundCloud)
        );
        assert_eq!(
            detect_from_source("YouTube Music.exe"),
            Some(Platform::YouTubeMusic)
        );
        assert_eq!(detect_from_source("Zvuk.exe"), Some(Platform::SberZvuk));
        assert_eq!(detect_from_source("Deezer.exe"), Some(Platform::Deezer));
        assert_eq!(detect_from_source("Tidal.exe"), Some(Platform::Tidal));
        assert_eq!(detect_from_source("AmazonMusic.exe"), Some(Platform::AmazonMusic));
    }

    #[test]
    fn detects_browsers_but_not_unknown_players() {
        assert_eq!(detect_from_source("Chrome"), Some(Platform::Browser));
        assert_eq!(
            detect_from_source("Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge"),
            Some(Platform::Browser)
        );
        assert_eq!(detect_from_source("firefox.exe"), Some(Platform::Browser));
        assert_eq!(
            detect_from_source("Yandex\\YandexBrowser\\Application\\browser.exe"),
            Some(Platform::Browser)
        );
        assert_eq!(detect_from_source(""), None);
        assert_eq!(detect_from_source("VLC media player"), None);
        assert!(is_browser_source("YandexBrowser"));
        assert!(is_browser_source(
            "Yandex\\YandexBrowser\\Application\\browser.exe"
        ));
        assert!(!is_browser_source("Spotify"));
    }

    #[test]
    fn yandex_music_desktop_is_not_a_browser() {
        for source in [
            "YandexMusic",
            "YandexMusic.exe",
            "Yandex.Music",
            "Yandex Music",
            "ru.yandex.desktop.music",
            "YandexDesktopMusic",
            "music.yandex.desktop",
        ] {
            assert!(
                is_yandex_music_player(source),
                "{source} must be recognized as the Yandex Music player"
            );
            assert!(
                !is_browser_source(source),
                "{source} must not be treated as a browser"
            );
            assert_eq!(detect_from_source(source), Some(Platform::Yandex), "{source}");
        }
        // Браузер Яндекса — наоборот.
        assert!(!is_yandex_music_player("YandexBrowser"));
        assert!(is_browser_source("Yandex Browser"));
    }
}
