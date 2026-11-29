use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use crate::consts::{
    ACTIFY_BUTTON_LABEL, ACTIFY_BUTTON_URL, ACTIVITY_URL_MAX_CHARS, FALLBACK_ACTIVITY_STATE, FALLBACK_TITLE,
    LISTEN_LABEL, MAX_BUTTONS, PAUSED_LABEL, WATCH_LABEL,
};
use crate::model::Track;

pub const ACTIVITY_TYPE_PLAYING: u32 = 0;
pub const ACTIVITY_TYPE_LISTENING: u32 = 2;
pub const ACTIVITY_TYPE_WATCHING: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivityTimestamps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivityAssets {
    pub large_image: String,
    pub large_text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivityButton {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Activity {
    #[serde(rename = "type")]
    pub activity_type: u32,
    pub details: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<ActivityAssets>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<ActivityButton>,
    pub timestamps: ActivityTimestamps,
    pub instance: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonPolicy {
    pub listen: bool,
    pub watch: bool,
    pub share_actify: bool,
}

impl Default for ButtonPolicy {
    fn default() -> Self {
        Self {
            listen: true,
            watch: true,
            share_actify: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PresenceInput<'a> {
    pub track: &'a Track,
    pub now_ms: u64,
    pub detected_at_ms: u64,
    pub details_text: &'a str,
    pub artwork_url: Option<&'a str>,
    pub activity_url: Option<&'a str>,
    pub buttons: ButtonPolicy,
}

pub fn activity_type_for(track: &Track) -> u32 {
    if track.platform.is_development() {
        ACTIVITY_TYPE_PLAYING
    } else if track.platform.is_video() {
        ACTIVITY_TYPE_WATCHING
    } else {
        ACTIVITY_TYPE_LISTENING
    }
}

pub fn build_activity(input: &PresenceInput<'_>) -> Activity {
    let track = input.track;
    let activity_type = activity_type_for(track);
    let details_text = input.details_text.trim();
    let details = if details_text.chars().count() >= 2 {
        details_text.to_string()
    } else {
        format!("{details_text} ")
    };
    let state_source = if track.artist.trim().is_empty() {
        track.platform.canonical_name()
    } else {
        track.artist.trim()
    };
    let state = if state_source.is_empty() {
        FALLBACK_ACTIVITY_STATE.to_string()
    } else {
        state_source.to_string()
    };
    let assets = input.artwork_url.and_then(|url| {
        let normalized = safe_activity_url(url)?;
        let large_text = if track.paused {
            format!(
                "{PAUSED_LABEL} · {} / {}",
                format_presence_time(track.position_ms),
                format_presence_time(track.duration_ms)
            )
        } else {
            track
                .album
                .as_deref()
                .map(str::trim)
                .filter(|album| !album.is_empty())
                .unwrap_or(&track.title)
                .to_string()
        };
        Some(ActivityAssets {
            large_image: normalized,
            large_text,
        })
    });
    let timestamps = timestamps_for(track, input.now_ms, input.detected_at_ms);
    let buttons = buttons_for(track, input.activity_url, &input.buttons);
    Activity {
        activity_type,
        details,
        state,
        assets,
        buttons,
        timestamps,
        instance: false,
    }
}

pub fn build_activity_value(input: &PresenceInput<'_>) -> Value {
    serde_json::to_value(build_activity(input)).unwrap_or(Value::Null)
}

pub fn build_clear_payload() -> Value {
    json!({ "pid": std::process::id() })
}

pub fn timestamps_for(track: &Track, now_ms: u64, detected_at_ms: u64) -> ActivityTimestamps {
    if track.platform.is_development() {
        return ActivityTimestamps {
            start: Some(detected_at_ms),
            end: None,
        };
    }
    if track.paused {
        return ActivityTimestamps {
            start: None,
            end: None,
        };
    }
    if track.duration_ms > track.position_ms {
        let start = now_ms.saturating_sub(track.position_ms);
        return ActivityTimestamps {
            start: Some(start),
            end: Some(start.saturating_add(track.duration_ms)),
        };
    }
    ActivityTimestamps {
        start: None,
        end: None,
    }
}

pub fn buttons_for(track: &Track, activity_url: Option<&str>, policy: &ButtonPolicy) -> Vec<ActivityButton> {
    let mut buttons = Vec::with_capacity(MAX_BUTTONS);
    let visual = track.platform.is_video();
    let enabled = if visual { policy.watch } else { policy.listen };
    if enabled && let Some(url) = activity_url.and_then(safe_activity_url) {
        buttons.push(ActivityButton {
            label: if visual { WATCH_LABEL } else { LISTEN_LABEL }.to_string(),
            url,
        });
    }
    if policy.share_actify && buttons.len() < MAX_BUTTONS {
        buttons.push(ActivityButton {
            label: ACTIFY_BUTTON_LABEL.to_string(),
            url: ACTIFY_BUTTON_URL.to_string(),
        });
    }
    buttons.truncate(MAX_BUTTONS);
    buttons
}

pub fn safe_activity_url(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return None;
    }
    let mut url = Url::parse(trimmed).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    const STRIPPED: [&str; 8] = [
        "utm_source",
        "utm_medium",
        "utm_campaign",
        "utm_term",
        "utm_content",
        "from",
        "ref",
        "source",
    ];
    let remaining: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| !STRIPPED.contains(&key.as_ref()))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if remaining.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(remaining);
    }
    let normalized = url.to_string();
    if normalized.chars().count() <= ACTIVITY_URL_MAX_CHARS {
        return Some(normalized);
    }
    url.set_query(None);
    url.set_fragment(None);
    let without_query = url.to_string();
    if without_query.chars().count() <= ACTIVITY_URL_MAX_CHARS {
        return Some(without_query);
    }
    Some(format!(
        "{}://{}/",
        url.scheme(),
        url.host_str().unwrap_or_default()
    ))
}

pub fn format_presence_time(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn details_text_for(track: &Track) -> String {
    let title = track.title.trim();
    if title.is_empty() {
        FALLBACK_TITLE.to_string()
    } else {
        title.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaKind, Track};
    use crate::platform::Platform;

    fn track(platform: Platform) -> Track {
        Track {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: Some("Album".to_string()),
            platform,
            kind: platform.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: "session".to_string(),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms: 30_000,
            duration_ms: 180_000,
            paused: false,
            foreground: false,
            live: platform.is_live(),
        }
    }

    fn input<'a>(item: &'a Track, artwork: Option<&'a str>, url: Option<&'a str>) -> PresenceInput<'a> {
        PresenceInput {
            track: item,
            now_ms: 1_000_000,
            detected_at_ms: 900_000,
            details_text: &item.title,
            artwork_url: artwork,
            activity_url: url,
            buttons: ButtonPolicy::default(),
        }
    }

    #[test]
    fn activity_type_matches_platform_kind() {
        let music = build_activity(&input(&track(Platform::Spotify), None, None));
        assert_eq!(music.activity_type, 2);
        let video = build_activity(&input(&track(Platform::YouTube), None, None));
        assert_eq!(video.activity_type, 3);
        let live = build_activity(&input(&track(Platform::Twitch), None, None));
        assert_eq!(live.activity_type, 3);
        let development = build_activity(&input(&track(Platform::VsCode), None, None));
        assert_eq!(development.activity_type, 0);
        assert!(MediaKind::Video.is_visual());
    }

    #[test]
    fn details_shorter_than_two_chars_is_padded() {
        let mut item = track(Platform::Spotify);
        item.title = "X".to_string();
        let activity = build_activity(&PresenceInput {
            details_text: "X",
            ..input(&item, None, None)
        });
        assert_eq!(activity.details, "X ");
        assert!(activity.details.chars().count() >= 2);

        let single_letter = build_activity(&PresenceInput {
            details_text: "Я",
            ..input(&item, None, None)
        });
        assert_eq!(single_letter.details, "Я ");
    }

    #[test]
    fn details_with_two_or_more_chars_are_kept_verbatim() {
        let activity = build_activity(&input(&track(Platform::Spotify), None, None));
        assert_eq!(activity.details, "Song");
    }

    #[test]
    fn timestamps_follow_progress_and_pause_rules() {
        let item = track(Platform::Spotify);
        let activity = build_activity(&input(&item, None, None));
        assert_eq!(activity.timestamps.start, Some(970_000));
        assert_eq!(activity.timestamps.end, Some(1_150_000));

        let mut paused = track(Platform::Spotify);
        paused.paused = true;
        let paused_activity = build_activity(&input(&paused, None, None));
        assert_eq!(paused_activity.timestamps.start, None);
        assert_eq!(paused_activity.timestamps.end, None);
        let json = serde_json::to_value(&paused_activity).expect("json");
        assert_eq!(json["timestamps"], json!({}));

        let mut no_progress = track(Platform::Spotify);
        no_progress.position_ms = 500;
        no_progress.duration_ms = 0;
        let no_progress_activity = build_activity(&input(&no_progress, None, None));
        assert_eq!(no_progress_activity.timestamps.start, None);

        let position_equal_duration = {
            let mut item = track(Platform::Spotify);
            item.position_ms = 180_000;
            build_activity(&input(&item, None, None))
        };
        assert_eq!(position_equal_duration.timestamps.start, None);

        let development = build_activity(&input(&track(Platform::PyCharm), None, None));
        assert_eq!(development.timestamps.start, Some(900_000));
        assert_eq!(development.timestamps.end, None);
    }

    #[test]
    fn live_streams_without_duration_keep_running_timestamps() {
        let mut live = track(Platform::Twitch);
        live.duration_ms = 0;
        live.position_ms = 0;
        let activity = build_activity(&input(&live, None, None));
        assert_eq!(activity.timestamps.start, None);
        assert_eq!(activity.activity_type, 3);
    }

    #[test]
    fn assets_only_use_public_http_urls() {
        let item = track(Platform::Spotify);
        let with_art = build_activity(&input(&item, Some("https://i.scdn.co/image/x.jpg"), None));
        let assets = with_art.assets.expect("assets");
        assert_eq!(assets.large_image, "https://i.scdn.co/image/x.jpg");
        assert_eq!(assets.large_text, "Album");

        let mut paused = item.clone();
        paused.paused = true;
        let paused_activity = build_activity(&input(&paused, Some("https://i.scdn.co/image/x.jpg"), None));
        assert_eq!(
            paused_activity.assets.expect("assets").large_text,
            "На паузе · 0:30 / 3:00"
        );

        assert!(
            build_activity(&input(&item, Some("file:///C:/art.jpg"), None))
                .assets
                .is_none()
        );
        assert!(
            build_activity(&input(&item, Some("not a url"), None))
                .assets
                .is_none()
        );
        assert!(build_activity(&input(&item, None, None)).assets.is_none());
    }

    #[test]
    fn state_uses_artist_then_platform() {
        let item = track(Platform::Spotify);
        assert_eq!(build_activity(&input(&item, None, None)).state, "Artist");

        let mut no_artist = track(Platform::Spotify);
        no_artist.artist = String::new();
        assert_eq!(build_activity(&input(&no_artist, None, None)).state, "Spotify");

        let mut video = track(Platform::YouTube);
        video.artist = String::new();
        assert_eq!(build_activity(&input(&video, None, None)).state, "YouTube");
    }

    #[test]
    fn buttons_respect_platform_and_limit() {
        let item = track(Platform::Spotify);
        let activity = build_activity(&input(&item, None, Some("https://open.spotify.com/track/1")));
        assert_eq!(activity.buttons.len(), 2);
        assert_eq!(activity.buttons[0].label, "Слушать");
        assert_eq!(activity.buttons[1].label, "Actify-rs");
        assert_eq!(activity.buttons[1].url, "https://github.com/peshk0v/Actify-rs");

        let video = track(Platform::Kick);
        let activity = build_activity(&input(&video, None, Some("https://kick.com/channel")));
        assert_eq!(activity.buttons[0].label, "Смотреть");

        let disabled = ButtonPolicy {
            listen: false,
            watch: false,
            share_actify: false,
        };
        let activity = build_activity(&PresenceInput {
            buttons: disabled,
            ..input(&item, None, Some("https://open.spotify.com/track/1"))
        });
        assert!(activity.buttons.is_empty());
        let json = serde_json::to_value(&activity).expect("json");
        assert!(json.get("buttons").is_none());

        let only_actify = ButtonPolicy {
            listen: false,
            watch: false,
            share_actify: true,
        };
        let activity = build_activity(&PresenceInput {
            buttons: only_actify,
            ..input(&item, None, None)
        });
        assert_eq!(activity.buttons.len(), 1);
    }

    #[test]
    fn safe_activity_url_strips_tracking_and_limits_length() {
        assert_eq!(
            safe_activity_url("https://example.com/watch?v=1&utm_source=x&ref=y&from=z"),
            Some("https://example.com/watch?v=1".to_string())
        );
        assert_eq!(safe_activity_url("javascript:alert(1)"), None);
        assert_eq!(safe_activity_url("not-a-url"), None);
        assert_eq!(safe_activity_url("file:///C:/x"), None);

        let long = format!("https://example.com/{}", "a".repeat(600));
        let limited = safe_activity_url(&long).expect("limited");
        assert!(limited.chars().count() <= ACTIVITY_URL_MAX_CHARS);
        assert_eq!(limited, "https://example.com/");

        let medium = format!("https://example.com/path?q={}", "b".repeat(600));
        let stripped = safe_activity_url(&medium).expect("stripped");
        assert_eq!(stripped, "https://example.com/path");
    }

    #[test]
    fn activity_serializes_to_discord_shape() {
        let item = track(Platform::Spotify);
        let activity = build_activity(&input(
            &item,
            Some("https://i.scdn.co/image/x.jpg"),
            Some("https://open.spotify.com/track/1"),
        ));
        let json = serde_json::to_value(&activity).expect("json");
        assert_eq!(json["type"], 2);
        assert_eq!(json["details"], "Song");
        assert_eq!(json["state"], "Artist");
        assert_eq!(json["instance"], false);
        assert_eq!(json["assets"]["large_image"], "https://i.scdn.co/image/x.jpg");
        assert_eq!(json["timestamps"]["start"], 970_000);
        assert_eq!(json["timestamps"]["end"], 1_150_000);
        assert_eq!(json["buttons"].as_array().map(Vec::len), Some(2));
        assert!(json.get("party").is_none());
    }

    #[test]
    fn presence_time_formatting_matches_legacy() {
        assert_eq!(format_presence_time(0), "0:00");
        assert_eq!(format_presence_time(59_999), "0:59");
        assert_eq!(format_presence_time(60_000), "1:00");
        assert_eq!(format_presence_time(3_725_000), "62:05");
    }

    #[test]
    fn clear_payload_includes_only_pid() {
        let payload = build_clear_payload();
        assert_eq!(payload.as_object().map(|object| object.len()), Some(1));
        assert_eq!(payload["pid"].as_u64(), Some(u64::from(std::process::id())));
    }
}
