use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::platform::Platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MediaKind {
    Music,
    Video,
    Live,
    Development,
}

impl MediaKind {
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Video | Self::Live)
    }

    pub const fn is_development(self) -> bool {
        matches!(self, Self::Development)
    }

    pub const fn is_live(self) -> bool {
        matches!(self, Self::Live)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub platform: Platform,
    pub kind: MediaKind,
    pub source: String,
    pub source_group: Option<String>,
    pub session_key: String,
    pub source_url: Option<String>,
    pub site: Option<String>,
    pub source_context: Option<String>,
    pub artwork_url: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub paused: bool,
    pub foreground: bool,
    pub live: bool,
}

impl Track {
    pub fn activity_key(&self) -> String {
        format!(
            "{}\u{0}{}\u{0}{}",
            self.platform.canonical_name(),
            self.title,
            self.artist
        )
    }

    pub fn carries_media_progress(&self) -> bool {
        self.duration_ms > 0 || self.platform.is_live() || self.platform.is_development()
    }

    pub fn with_progress(&self, position_ms: u64, duration_ms: u64, paused: bool) -> Self {
        let mut next = self.clone();
        next.position_ms = position_ms;
        next.duration_ms = duration_ms;
        next.paused = paused;
        next
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaSnapshot {
    pub tracks: Vec<Track>,
    pub primary: Option<Track>,
    pub captured_at_ms: u64,
    #[serde(skip)]
    pub captured_at: Instant,
}

impl MediaSnapshot {
    pub fn empty(captured_at: Instant, captured_at_ms: u64) -> Self {
        Self {
            tracks: Vec::new(),
            primary: None,
            captured_at_ms,
            captured_at,
        }
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.tracks == other.tracks && self.primary == other.primary
    }
}

pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or_default()
}

/// Публичный HTTP(S)-адрес с непустым хостом.
pub fn is_http_url(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 2048 {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    let rest = match lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    {
        Some(rest) => rest,
        None => return false,
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or(host);
    !host.is_empty() && !host.starts_with(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(platform: Platform, title: &str) -> Track {
        Track {
            title: title.to_string(),
            artist: "Artist".to_string(),
            album: None,
            platform,
            kind: platform.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: "key".to_string(),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms: 0,
            duration_ms: 0,
            paused: false,
            foreground: false,
            live: platform.is_live(),
        }
    }

    #[test]
    fn activity_key_uses_platform_display_name_like_legacy() {
        let item = track(Platform::Yandex, "Song");
        assert_eq!(item.activity_key(), "Яндекс Музыка\u{0}Song\u{0}Artist");
    }

    #[test]
    fn media_progress_requires_duration_live_or_development() {
        assert!(!track(Platform::Spotify, "Song").carries_media_progress());
        let mut with_duration = track(Platform::Spotify, "Song");
        with_duration.duration_ms = 1000;
        assert!(with_duration.carries_media_progress());
        assert!(track(Platform::Twitch, "Stream").carries_media_progress());
        assert!(track(Platform::VsCode, "main.rs").carries_media_progress());
    }

    #[test]
    fn http_urls_are_accepted_and_other_schemes_rejected() {
        assert!(is_http_url("https://github.com/peshk0v/Actify-rs"));
        assert!(is_http_url(" http://example.com/path?q=1 "));
        assert!(!is_http_url("javascript:alert(1)"));
        assert!(!is_http_url("file:///C:/actify.exe"));
        assert!(!is_http_url("https://"));
        assert!(!is_http_url(""));
    }

    #[test]
    fn snapshot_same_content_ignores_capture_timestamp() {
        let instant = Instant::now();
        let left = MediaSnapshot::empty(instant, 1);
        let right = MediaSnapshot::empty(instant + std::time::Duration::from_secs(1), 2);
        assert!(left.same_content(&right));
    }
}
