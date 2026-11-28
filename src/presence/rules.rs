use crate::consts::PRESENCE_RETRY_DELAYS;
use crate::model::Track;
use crate::platform::Platform;

pub fn track_key(track: &Track) -> String {
    format!(
        "{}\u{0}{}\u{0}{}",
        track.title,
        track.artist,
        track.platform.key()
    )
}

pub fn presence_signature(
    track: &Track,
    details: &str,
    artwork_url: Option<&str>,
    url: Option<&str>,
) -> String {
    [
        track_key(track),
        track.session_key.clone(),
        track.source_context.clone().unwrap_or_default(),
        track.album.clone().unwrap_or_default(),
        artwork_url.unwrap_or_default().to_string(),
        url.unwrap_or_default().to_string(),
        track.paused.to_string(),
        track.duration_ms.to_string(),
        details.to_string(),
    ]
    .join("\u{0}")
}

pub fn retry_delay(attempt: usize) -> Option<std::time::Duration> {
    PRESENCE_RETRY_DELAYS.get(attempt).copied()
}

pub fn should_publish(track: &Track, enabled: bool, hidden: bool, show_paused: bool) -> bool {
    enabled && !hidden && (!track.paused || show_paused) && track.carries_media_progress()
}

pub fn blocked_reason(track: &Track, enabled: bool, hidden: bool, show_paused: bool) -> Option<&'static str> {
    if !enabled {
        Some("platform_disabled")
    } else if hidden {
        Some("activity_hidden")
    } else if track.paused && !show_paused {
        Some("paused_by_preference")
    } else if !track.carries_media_progress() {
        Some("no_media_progress")
    } else {
        None
    }
}

pub fn client_id_for(track: &Track) -> &'static str {
    track.platform.client_id()
}

pub fn platform_key(track: &Track) -> &'static str {
    track.platform.key()
}

pub fn is_development(platform: Platform) -> bool {
    platform.is_development()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;

    fn track(platform: Platform, paused: bool, duration_ms: u64) -> Track {
        Track {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: Some("Album".to_string()),
            platform,
            kind: platform.kind(),
            source: "source".to_string(),
            source_group: None,
            session_key: "session".to_string(),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms: 0,
            duration_ms,
            paused,
            foreground: false,
            live: platform.is_live(),
        }
    }

    #[test]
    fn signature_changes_with_progress_metadata_only() {
        let base = track(Platform::Spotify, false, 1000);
        let signature = presence_signature(&base, "Song", Some("https://art"), None);
        let mut moved = base.clone();
        moved.position_ms = 500;
        assert_eq!(
            signature,
            presence_signature(&moved, "Song", Some("https://art"), None),
            "position updates must not spend RPC updates"
        );
        let mut paused = base.clone();
        paused.paused = true;
        assert_ne!(
            signature,
            presence_signature(&paused, "Song", Some("https://art"), None)
        );
        assert_ne!(
            signature,
            presence_signature(&base, "Song", Some("https://other"), None)
        );
        let mut album = base.clone();
        album.album = Some("Other".to_string());
        assert_ne!(
            signature,
            presence_signature(&album, "Song", Some("https://art"), None)
        );
    }

    #[test]
    fn retry_delays_match_legacy_schedule() {
        let delays: Vec<u128> = (0..5)
            .filter_map(retry_delay)
            .map(|delay| delay.as_millis())
            .collect();
        assert_eq!(delays, vec![350, 900, 1800, 3500, 6000]);
        assert!(retry_delay(5).is_none());
    }

    #[test]
    fn publish_gate_applies_all_filters() {
        let playing = track(Platform::Spotify, false, 1000);
        let paused = track(Platform::Spotify, true, 1000);
        assert!(should_publish(&playing, true, false, false));
        assert!(!should_publish(&paused, true, false, false));
        assert!(should_publish(&paused, true, false, true));
        assert!(!should_publish(&playing, false, false, true));
        assert!(!should_publish(&playing, true, true, true));
        assert!(!should_publish(
            &track(Platform::Spotify, false, 0),
            true,
            false,
            true
        ));
        assert!(should_publish(
            &track(Platform::Twitch, false, 0),
            true,
            false,
            true
        ));
        assert!(should_publish(
            &track(Platform::VsCode, false, 0),
            true,
            false,
            true
        ));
    }

    #[test]
    fn blocked_reason_prioritizes_platform_then_hidden_then_pause() {
        let paused = track(Platform::Spotify, true, 1000);
        assert_eq!(
            blocked_reason(&paused, false, true, false),
            Some("platform_disabled")
        );
        assert_eq!(
            blocked_reason(&paused, true, true, false),
            Some("activity_hidden")
        );
        assert_eq!(
            blocked_reason(&paused, true, false, false),
            Some("paused_by_preference")
        );
        assert_eq!(blocked_reason(&paused, true, false, true), None);
        assert_eq!(
            blocked_reason(&track(Platform::Spotify, false, 0), true, false, true),
            Some("no_media_progress")
        );
    }

    #[test]
    fn client_id_follows_platform() {
        assert_eq!(
            client_id_for(&track(Platform::Kick, false, 0)),
            "1534302251844108328"
        );
        assert_eq!(
            client_id_for(&track(Platform::Rider, false, 0)),
            "1534356089376739398"
        );
        assert_eq!(platform_key(&track(Platform::YouTube, false, 0)), "youtube-video");
        assert!(is_development(Platform::AndroidStudio));
        assert!(!is_development(Platform::Spotify));
    }
}
