//! Поисковые ссылки, провайдерные URL и иконки IDE.
//!
//! Карта повторяет `targets` из legacy `resolveTrackInfoUncached`; кнопка
//! «Слушать»/«Смотреть» берёт провайдерный URL, иначе эту поисковую ссылку.

use std::sync::OnceLock;

use regex::Regex;

use crate::platform::Platform;

const VSCODE_ICON: &str =
    "https://raw.githubusercontent.com/awariac/vscode-discord-rich-presence/master/images/logo.png";
const JETBRAINS_ICON_PREFIX: &str =
    "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application";

/// Иконки для IDE: у платформы нет обложки из медиа-сессии.
pub fn development_icon_url(platform: Platform) -> Option<&'static str> {
    let icon = match platform {
        Platform::VsCode => VSCODE_ICON,
        Platform::IntelliJ => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/idea.png"
        }
        Platform::PyCharm => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/pycharm.png"
        }
        Platform::WebStorm => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/webstorm.png"
        }
        Platform::RustRover => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/rustrover.png"
        }
        Platform::Clion => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/clion.png"
        }
        Platform::GoLand => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/goland.png"
        }
        Platform::PhpStorm => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/phpstorm.png"
        }
        Platform::Rider => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/rider.png"
        }
        Platform::RubyMine => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/rubymine.png"
        }
        Platform::DataGrip => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/datagrip.png"
        }
        Platform::AndroidStudio => {
            "https://raw.githubusercontent.com/pandier/intellij-discord-rp/main/icons/application/androidstudio.png"
        }
        _ => return None,
    };
    debug_assert!(icon.starts_with(JETBRAINS_ICON_PREFIX) || icon.starts_with("https://"));
    Some(icon)
}

/// `encodeURIComponent`-совместимое кодирование.
pub fn encode_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// Поисковая ссылка платформы. `None` для IDE и неизвестных источников.
pub fn search_url(platform: Platform, query: &str) -> Option<String> {
    let encoded = encode_component(query.trim());
    let url = match platform {
        Platform::Browser => format!("https://www.google.com/search?q={encoded}"),
        Platform::Yandex => format!("https://music.yandex.ru/search?text={encoded}"),
        Platform::Apple => format!("https://music.apple.com/search?term={encoded}"),
        Platform::SoundCloud => format!("https://soundcloud.com/search?q={encoded}"),
        Platform::YouTubeMusic => format!("https://music.youtube.com/search?q={encoded}"),
        Platform::YouTube => format!("https://www.youtube.com/results?search_query={encoded}"),
        Platform::VkVideo => format!("https://vkvideo.ru/search?q={encoded}"),
        Platform::VkMusic => format!("https://vk.com/audio?q={encoded}"),
        Platform::AmazonMusic => format!("https://music.amazon.com/search/{encoded}"),
        Platform::Deezer => format!("https://www.deezer.com/search/{encoded}"),
        Platform::Tidal => format!("https://tidal.com/search?q={encoded}"),
        Platform::SberZvuk => format!("https://zvuk.com/search?query={encoded}"),
        Platform::Spotify => format!("https://open.spotify.com/search/{encoded}"),
        Platform::Rutube => format!("https://rutube.ru/search/?query={encoded}"),
        Platform::DisneyPlus => format!("https://www.disneyplus.com/search?q={encoded}"),
        Platform::Netflix => format!("https://www.netflix.com/search?q={encoded}"),
        Platform::Kinopoisk => format!("https://www.kinopoisk.ru/index.php?kp_query={encoded}"),
        Platform::Twitch => format!("https://www.twitch.tv/search?term={encoded}"),
        Platform::Kick => format!("https://kick.com/search?query={encoded}"),
        _ => return None,
    };
    Some(url)
}

/// Принадлежит ли URL платформе (`isPlatformSourceUrl`).
pub fn is_platform_source_url(platform: Platform, value: &str) -> bool {
    if value.trim().is_empty() {
        return false;
    }
    let Some(host) = crate::detect::url_host(value) else {
        return false;
    };
    let hosts: &[&str] = match platform {
        Platform::VkVideo => &["vkvideo.ru", "vk.com"],
        Platform::Rutube => &["rutube.ru"],
        Platform::Kinopoisk => &["kinopoisk.ru"],
        Platform::Twitch => &["twitch.tv"],
        Platform::Kick => &["kick.com"],
        Platform::SoundCloud => &["soundcloud.com"],
        Platform::YouTube => &["youtube.com", "youtu.be"],
        Platform::YouTubeMusic => &["music.youtube.com"],
        Platform::Spotify => &["open.spotify.com", "spotify.com"],
        Platform::Yandex => &["music.yandex.ru", "music.yandex.com"],
        Platform::Apple => &["music.apple.com"],
        Platform::VkMusic => &["vk.com"],
        Platform::AmazonMusic => &["music.amazon.com", "amazonmusic.com"],
        Platform::Deezer => &["deezer.com"],
        Platform::Tidal => &["tidal.com"],
        Platform::SberZvuk => &["zvuk.com"],
        Platform::DisneyPlus => &["disneyplus.com"],
        Platform::Netflix => &["netflix.com"],
        _ => &[],
    };
    hosts
        .iter()
        .any(|candidate| host == *candidate || host.ends_with(&format!(".{candidate}")))
}

fn kick_channel_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)\s+Stream\s+-\s+Watch Live on Kick$").expect("static kick title regex")
    })
}

/// Прямой URL канала для live-платформы (`Kick`/`Twitch`).
pub fn live_platform_url(platform: Platform, title: &str, artist: &str) -> Option<String> {
    match platform {
        Platform::Kick => {
            let captured = kick_channel_pattern().captures(title.trim())?;
            let channel = captured.get(1)?.as_str().trim();
            if channel.is_empty() {
                return None;
            }
            Some(format!("https://kick.com/{}", encode_component(channel)))
        }
        Platform::Twitch => {
            let channel = artist.trim();
            if channel.is_empty() || channel.to_lowercase().contains("неизвест") {
                return None;
            }
            Some(format!("https://www.twitch.tv/{}", encode_component(channel)))
        }
        _ => None,
    }
}

/// Ссылка для кнопки: провайдерный URL, иначе поиск.
pub fn activity_url(platform: Platform, query: &str, provider_url: Option<&str>) -> Option<String> {
    provider_url
        .map(str::to_string)
        .or_else(|| search_url(platform, query))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::PLATFORMS;

    #[test]
    fn every_non_development_platform_has_a_search_url() {
        for entry in PLATFORMS {
            let url = search_url(entry.platform, "song artist");
            if entry.kind == crate::model::MediaKind::Development {
                assert!(url.is_none(), "{} must not have a search URL", entry.key);
            } else {
                let url = url.unwrap_or_else(|| panic!("{} has no search URL", entry.key));
                assert!(url.starts_with("https://"), "{} must use https", entry.key);
                assert!(url.contains("song%20artist"), "{} lost the query", entry.key);
            }
        }
    }

    #[test]
    fn search_targets_match_legacy_map() {
        assert_eq!(
            search_url(Platform::Kinopoisk, "Коп-звезда").as_deref(),
            Some(
                "https://www.kinopoisk.ru/index.php?kp_query=%D0%9A%D0%BE%D0%BF-%D0%B7%D0%B2%D0%B5%D0%B7%D0%B4%D0%B0"
            )
        );
        assert_eq!(
            search_url(Platform::Netflix, "Show").as_deref(),
            Some("https://www.netflix.com/search?q=Show")
        );
        assert_eq!(
            search_url(Platform::Spotify, "a b").as_deref(),
            Some("https://open.spotify.com/search/a%20b")
        );
        assert_eq!(
            search_url(Platform::YouTube, "a&b").as_deref(),
            Some("https://www.youtube.com/results?search_query=a%26b")
        );
        assert_eq!(search_url(Platform::IntelliJ, "Actify"), None);
    }

    #[test]
    fn encoding_is_percent_based_and_utf8_safe() {
        assert_eq!(encode_component("abc-_.~"), "abc-_.~");
        assert_eq!(encode_component("a b"), "a%20b");
        assert_eq!(encode_component("Яндекс"), "%D0%AF%D0%BD%D0%B4%D0%B5%D0%BA%D1%81");
    }

    #[test]
    fn platform_source_urls_accept_subdomains_only() {
        assert!(is_platform_source_url(
            Platform::Yandex,
            "https://music.yandex.ru/album/1"
        ));
        assert!(is_platform_source_url(
            Platform::Twitch,
            "https://www.twitch.tv/foo"
        ));
        assert!(is_platform_source_url(Platform::YouTube, "https://youtu.be/x"));
        assert!(!is_platform_source_url(
            Platform::Yandex,
            "https://example.com/music.yandex.ru"
        ));
        assert!(is_platform_source_url(
            Platform::VkVideo,
            "https://vk.com/video-1"
        ));
        assert!(!is_platform_source_url(Platform::Spotify, "not a url"));
        assert!(!is_platform_source_url(Platform::Browser, "https://example.com"));
    }

    #[test]
    fn live_channel_urls_follow_legacy_rules() {
        assert_eq!(
            live_platform_url(Platform::Kick, "JesusAVGN Stream - Watch Live on Kick", ""),
            Some("https://kick.com/JesusAVGN".to_string())
        );
        assert_eq!(
            live_platform_url(Platform::Twitch, "Stream", "grp"),
            Some("https://www.twitch.tv/grp".to_string())
        );
        assert_eq!(
            live_platform_url(Platform::Twitch, "Stream", "Неизвестный исполнитель"),
            None
        );
        assert_eq!(live_platform_url(Platform::Kick, "Random title", ""), None);
        assert_eq!(live_platform_url(Platform::YouTube, "Clip", "Channel"), None);
    }

    #[test]
    fn activity_url_prefers_provider_url() {
        assert_eq!(
            activity_url(
                Platform::Spotify,
                "Song",
                Some("https://open.spotify.com/track/1")
            )
            .as_deref(),
            Some("https://open.spotify.com/track/1")
        );
        assert_eq!(
            activity_url(Platform::SberZvuk, "Song", None).as_deref(),
            Some("https://zvuk.com/search?query=Song")
        );
    }

    #[test]
    fn development_icons_exist_for_every_ide() {
        for entry in PLATFORMS
            .iter()
            .filter(|entry| entry.kind == crate::model::MediaKind::Development)
        {
            let icon =
                development_icon_url(entry.platform).unwrap_or_else(|| panic!("{} has no icon", entry.key));
            assert!(icon.starts_with("https://"), "{}", entry.key);
        }
        assert_eq!(development_icon_url(Platform::Spotify), None);
    }
}
