use std::time::Instant;

use tracing::debug;

use crate::config::Config;
use crate::consts::{PAUSED_AUTO_CLEAR, PRESENCE_MISSING_GRACE};
use crate::model::{MediaSnapshot, Track};
use crate::presence::payload::{ButtonPolicy, details_text_for, safe_activity_url};
use crate::presence::rules::{blocked_reason, presence_signature};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Publish,
    Clear,
    Hold,
}

#[derive(Debug, Clone)]
pub struct Verdict {
    pub track: Track,
    pub signature: String,
    pub details: String,
    pub artwork: Option<String>,
    pub url: Option<String>,
    pub buttons: ButtonPolicy,
}

impl Verdict {
    pub fn publishable_track(&self) -> Track {
        let mut track = self.track.clone();
        track.artwork_url = self.artwork.clone();
        track.source_url = self.url.clone();
        track
    }
}

pub struct Resolver {
    current: Option<Track>,
    detected_at_ms: u64,
    empty_since: Option<Instant>,
    paused_since: Option<Instant>,
    started_at: Instant,
}

impl Default for Resolver {
    fn default() -> Self {
        Self::new()
    }
}

impl Resolver {
    pub fn new() -> Self {
        Self {
            current: None,
            detected_at_ms: 0,
            empty_since: None,
            paused_since: None,
            started_at: Instant::now(),
        }
    }

    pub fn current(&self) -> Option<&Track> {
        self.current.as_ref()
    }

    pub fn detected_at_ms(&self) -> u64 {
        self.detected_at_ms
    }

    pub fn empty_since(&self) -> Option<Instant> {
        self.empty_since
    }

    pub fn paused_since(&self) -> Option<Instant> {
        self.paused_since
    }

    /// Внешний кандидат (IDE): побеждает медиа-сессию, пока окно IDE на
    /// переднем плане или пока ничего реально не играет.
    ///
    /// Legacy решал это в bridge (`prefer_development`), но окна там передавались
    /// вместе с SMTC-снимком. Здесь окна приходят отдельным потоком рабочего
    /// стола, поэтому приоритет проверяется перед выбором `primary`.
    pub fn prefer_development(
        &mut self,
        development: &Track,
        playing_media: bool,
        now: Instant,
        now_ms: u64,
    ) -> Decision {
        let active = development.foreground || !playing_media;
        if active {
            self.adopt(development.clone(), now, now_ms);
        } else if self
            .current
            .as_ref()
            .is_some_and(|track| track.platform.is_development())
        {
            // IDE потеряло передний план и заиграла музыка — уступаем ей,
            // как только придёт снимок SMTC.
            self.reset();
        }
        Decision::Hold
    }

    /// Принимает внешний трек как текущий (без переоценки фильтров).
    fn adopt(&mut self, track: Track, now: Instant, now_ms: u64) {
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.session_key == track.session_key)
        {
            if let Some(current) = self.current.as_mut() {
                current.foreground = track.foreground;
            }
            return;
        }
        self.empty_since = None;
        self.paused_since = None;
        self.detected_at_ms = now_ms;
        debug!(
            stage = "track.development",
            title = %track.title,
            platform = track.platform.key(),
            foreground = track.foreground,
            uptime_ms = now.saturating_duration_since(self.started_at).as_millis() as u64,
        );
        self.current = Some(track);
    }

    pub fn on_snapshot(
        &mut self,
        snapshot: &MediaSnapshot,
        config: &Config,
        now: Instant,
        now_ms: u64,
    ) -> Decision {
        let Some(mut track) = snapshot.primary.clone() else {
            return self.handle_empty(now);
        };
        self.empty_since = None;
        let same_session = self
            .current
            .as_ref()
            .is_some_and(|current| current.session_key == track.session_key);
        if !same_session {
            self.detected_at_ms = now_ms;
            self.paused_since = None;
            debug!(stage = "track.changed", title = %track.title, platform = track.platform.key());
        } else if let Some(current) = self.current.as_ref() {
            // Метаданные (обложка, ссылка, альбом) приходят из отдельного
            // резолвера и должны переживать обновления позиции.
            if track.artwork_url.is_none() {
                track.artwork_url = current.artwork_url.clone();
            }
            if track.source_url.is_none() {
                track.source_url = current.source_url.clone();
            }
            if track.album.is_none() {
                track.album = current.album.clone();
            }
        }
        if track.paused {
            if self.paused_since.is_none() {
                self.paused_since = Some(now);
            }
        } else {
            self.paused_since = None;
        }
        self.current = Some(track);
        self.evaluate(config, now)
    }

    /// Дополняет текущий трек результатом резолвера метаданных.
    ///
    /// Без этого обложка и провайдерная ссылка попадали только в UI, а Discord
    /// публиковал `assets.large_image` из сырого SMTC-снимка (обычно `None`).
    pub fn apply_enrichment(&mut self, artwork: Option<String>, url: Option<String>, album: Option<String>) {
        let Some(track) = self.current.as_mut() else {
            return;
        };
        if let Some(artwork) = artwork.filter(|value| !value.trim().is_empty()) {
            track.artwork_url = Some(artwork);
        }
        if let Some(url) = url.filter(|value| !value.trim().is_empty()) {
            track.source_url = Some(url);
        }
        if let Some(album) = album.filter(|value| !value.trim().is_empty()) {
            track.album = Some(album);
        }
    }

    pub fn on_tick(&mut self, config: &Config, now: Instant) -> Decision {
        if let Some(since) = self.empty_since {
            if now >= since + PRESENCE_MISSING_GRACE {
                debug!(stage = "presence.grace_expired");
                self.reset();
                return Decision::Clear;
            }
            return Decision::Hold;
        }
        self.evaluate(config, now)
    }

    fn handle_empty(&mut self, now: Instant) -> Decision {
        self.paused_since = None;
        if self.current.is_none() {
            return Decision::Hold;
        }
        match self.empty_since {
            Some(since) if now >= since + PRESENCE_MISSING_GRACE => {
                debug!(stage = "presence.grace_expired");
                self.reset();
                Decision::Clear
            }
            Some(_) => Decision::Hold,
            None => {
                debug!(stage = "presence.empty_grace_period");
                self.empty_since = Some(now);
                Decision::Hold
            }
        }
    }

    fn evaluate(&mut self, config: &Config, now: Instant) -> Decision {
        let Some(track) = self.current.as_ref() else {
            return Decision::Hold;
        };
        if track.paused
            && let Some(since) = self.paused_since
            && now >= since + PAUSED_AUTO_CLEAR
        {
            debug!(stage = "track.paused_expired", title = %track.title);
            self.reset();
            return Decision::Clear;
        }
        let enabled = config.is_platform_enabled(track.platform);
        let hidden = config.is_hidden(track);
        match blocked_reason(track, enabled, hidden, config.show_paused_track) {
            Some(reason) => {
                debug!(
                    stage = "presence.blocked",
                    reason,
                    platform = track.platform.key()
                );
                Decision::Clear
            }
            None => Decision::Publish,
        }
    }

    pub fn reset(&mut self) {
        self.current = None;
        self.empty_since = None;
        self.paused_since = None;
    }

    /// Уступает IDE, если оно на переднем плане.
    ///
    /// Вызывается после обработки снимка, когда можно честно ответить на вопрос
    /// «играет ли медиа»: `primary` с паузой — нет.
    pub fn adopt_development(&mut self, development: &Track, now: Instant, now_ms: u64) -> bool {
        let playing_media = self.current.as_ref().is_some_and(|track| !track.paused)
            && !self
                .current
                .as_ref()
                .is_some_and(|track| track.platform.is_development());
        let before = self.current.as_ref().map(|track| track.session_key.clone());
        self.prefer_development(development, playing_media, now, now_ms);
        self.current.as_ref().map(|track| track.session_key.clone()) != before
    }

    pub fn verdict(&self, config: &Config) -> Option<Verdict> {
        let track = self.current.clone()?;
        let details = details_text_for(&track);
        let artwork = track.artwork_url.as_deref().and_then(safe_activity_url);
        let url = track.source_url.as_deref().and_then(safe_activity_url);
        let signature = presence_signature(&track, &details, artwork.as_deref(), url.as_deref());
        let buttons = ButtonPolicy {
            listen: config.show_listen_button,
            watch: config.show_watch_button,
            share_actify: config.share_actify,
        };
        Some(Verdict {
            track,
            signature,
            details,
            artwork,
            url,
            buttons,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use crate::platform::Platform;

    fn track(platform: Platform, title: &str, paused: bool, duration_ms: u64) -> Track {
        Track {
            title: title.to_string(),
            artist: "Artist".to_string(),
            album: Some("Album".to_string()),
            platform,
            kind: platform.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: format!("session-{title}"),
            source_url: Some("https://open.spotify.com/track/1?utm_source=x".to_string()),
            site: None,
            source_context: None,
            artwork_url: Some("https://i.scdn.co/image/x.jpg".to_string()),
            position_ms: 0,
            duration_ms,
            paused,
            foreground: false,
            live: platform.is_live(),
        }
    }

    fn snapshot(item: Track) -> MediaSnapshot {
        MediaSnapshot {
            tracks: vec![item.clone()],
            primary: Some(item),
            captured_at_ms: 0,
            captured_at: Instant::now(),
        }
    }

    fn empty_snapshot() -> MediaSnapshot {
        MediaSnapshot::empty(Instant::now(), 0)
    }

    #[test]
    fn playing_track_is_published_with_normalized_urls() {
        let mut resolver = Resolver::new();
        let config = Config::default();
        let decision = resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "Song", false, 1000)),
            &config,
            Instant::now(),
            1,
        );
        assert_eq!(decision, Decision::Publish);
        let verdict = resolver.verdict(&config).expect("verdict");
        assert_eq!(verdict.details, "Song");
        assert_eq!(verdict.url.as_deref(), Some("https://open.spotify.com/track/1"));
        assert_eq!(verdict.artwork.as_deref(), Some("https://i.scdn.co/image/x.jpg"));
        assert!(verdict.buttons.listen);
        assert!(verdict.buttons.watch);
        assert!(verdict.buttons.share_actify);
        let publishable = verdict.publishable_track();
        assert_eq!(
            publishable.source_url.as_deref(),
            Some("https://open.spotify.com/track/1")
        );
    }

    #[test]
    fn pause_is_cleared_by_default_and_shown_on_request() {
        let config = Config::default();
        let now = Instant::now();
        let mut resolver = Resolver::new();
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Spotify, "Song", true, 1000)),
                &config,
                now,
                1
            ),
            Decision::Clear
        );

        let showing = Config {
            show_paused_track: true,
            ..Config::default()
        };
        let mut resolver = Resolver::new();
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Spotify, "Song", true, 1000)),
                &showing,
                now,
                1
            ),
            Decision::Publish
        );
    }

    #[test]
    fn disabled_platform_and_hidden_activity_are_cleared() {
        let now = Instant::now();
        let mut resolver = Resolver::new();
        let mut config = Config::default();
        config.set_platform_enabled(Platform::Spotify, false);
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Spotify, "Song", false, 1000)),
                &config,
                now,
                1
            ),
            Decision::Clear
        );

        config.set_platform_enabled(Platform::Spotify, true);
        config
            .hidden_activities
            .push("Spotify\u{0}Song\u{0}Artist".to_string());
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Spotify, "Song", false, 1000)),
                &config,
                now,
                1
            ),
            Decision::Clear
        );
    }

    #[test]
    fn blocked_domain_is_cleared() {
        let now = Instant::now();
        let mut resolver = Resolver::new();
        let config = Config {
            blocked_domains: vec!["spotify.com".to_string()],
            ..Config::default()
        };
        let mut item = track(Platform::Spotify, "Song", false, 1000);
        item.site = Some("open.spotify.com".to_string());
        assert_eq!(
            resolver.on_snapshot(&snapshot(item), &config, now, 1),
            Decision::Clear
        );
    }

    #[test]
    fn foreground_development_wins_over_playing_media() {
        let config = Config::default();
        let start = Instant::now();
        let mut resolver = Resolver::new();
        resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "Song", false, 200_000)),
            &config,
            start,
            1,
        );
        let mut ide = crate::ide::development_track(&crate::windows::window::WindowInfo {
            handle: 1,
            title: "main.rs — Actify — Visual Studio Code".to_string(),
            class_name: "Chrome_WidgetWin_1".to_string(),
            process: "code".to_string(),
            foreground: false,
        })
        .expect("ide track");
        assert!(
            !resolver.adopt_development(&ide, start, 2),
            "background IDE must not replace playing music"
        );
        ide.foreground = true;
        assert!(resolver.adopt_development(&ide, start, 3));
        assert_eq!(
            resolver.current().map(|track| track.platform),
            Some(Platform::VsCode)
        );
        // Повторный тик с тем же окном ничего не меняет.
        assert!(!resolver.adopt_development(&ide, start, 4));
    }

    #[test]
    fn development_wins_when_media_is_paused_or_absent() {
        let config = Config::default();
        let start = Instant::now();
        let mut resolver = Resolver::new();
        resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "Song", true, 200_000)),
            &config,
            start,
            1,
        );
        let ide = crate::ide::development_track(&crate::windows::window::WindowInfo {
            handle: 1,
            title: "lib.rs — Actify — RustRover".to_string(),
            class_name: "SunAwtFrame".to_string(),
            process: "rustrover64".to_string(),
            foreground: false,
        })
        .expect("ide track");
        assert!(resolver.adopt_development(&ide, start, 2));
        assert_eq!(
            resolver.current().map(|track| track.platform),
            Some(Platform::RustRover)
        );
        assert_eq!(resolver.verdict(&config).expect("verdict").track.title, "lib.rs");
    }

    #[test]
    fn empty_snapshot_holds_for_grace_then_clears_on_tick() {
        let config = Config::default();
        let start = Instant::now();
        let mut resolver = Resolver::new();
        resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "Song", false, 1000)),
            &config,
            start,
            1,
        );
        assert_eq!(
            resolver.on_snapshot(&empty_snapshot(), &config, start + Duration::from_secs(1), 2),
            Decision::Hold
        );
        assert_eq!(
            resolver.on_tick(&config, start + Duration::from_secs(29)),
            Decision::Hold
        );
        assert_eq!(
            resolver.on_tick(&config, start + Duration::from_secs(31)),
            Decision::Clear
        );
        assert!(resolver.current().is_none());
        assert_eq!(
            resolver.on_tick(&config, start + Duration::from_secs(40)),
            Decision::Hold
        );
    }

    #[test]
    fn empty_snapshot_without_current_track_is_ignored() {
        let config = Config::default();
        let mut resolver = Resolver::new();
        assert_eq!(
            resolver.on_snapshot(&empty_snapshot(), &config, Instant::now(), 1),
            Decision::Hold
        );
        assert!(resolver.empty_since().is_none());
    }

    #[test]
    fn paused_track_expires_after_sixty_seconds() {
        let config = Config {
            show_paused_track: true,
            ..Config::default()
        };
        let start = Instant::now();
        let item = track(Platform::Spotify, "Song", true, 1000);
        let mut resolver = Resolver::new();
        assert_eq!(
            resolver.on_snapshot(&snapshot(item.clone()), &config, start, 1),
            Decision::Publish
        );
        assert_eq!(
            resolver.on_tick(&config, start + Duration::from_secs(30)),
            Decision::Publish
        );
        assert_eq!(
            resolver.on_tick(&config, start + Duration::from_secs(61)),
            Decision::Clear
        );
        assert!(resolver.current().is_none());
    }

    #[test]
    fn resuming_playback_resets_the_pause_timer() {
        let config = Config {
            show_paused_track: true,
            ..Config::default()
        };
        let start = Instant::now();
        let mut resolver = Resolver::new();
        resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "Song", true, 1000)),
            &config,
            start,
            1,
        );
        resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "Song", false, 1000)),
            &config,
            start + Duration::from_secs(10),
            2,
        );
        assert!(resolver.paused_since().is_none());
        assert_eq!(
            resolver.on_tick(&config, start + Duration::from_secs(90)),
            Decision::Publish
        );
    }

    #[test]
    fn enrichment_reaches_verdict_and_survives_position_updates() {
        let config = Config::default();
        let start = Instant::now();
        let mut resolver = Resolver::new();
        let mut item = track(Platform::Yandex, "Song", false, 200_000);
        item.artwork_url = None;
        item.source_url = None;
        item.album = None;
        let mut first_snapshot = snapshot(item.clone());
        resolver.on_snapshot(&first_snapshot, &config, start, 1);
        assert!(resolver.verdict(&config).expect("verdict").artwork.is_none());

        resolver.apply_enrichment(
            Some("https://avatars.yandex.net/get-music-content/1/600x600".to_string()),
            Some("https://music.yandex.ru/album/1/track/2".to_string()),
            Some("ДИНАСТИЯ".to_string()),
        );
        let verdict = resolver.verdict(&config).expect("verdict");
        assert_eq!(
            verdict.artwork.as_deref(),
            Some("https://avatars.yandex.net/get-music-content/1/600x600")
        );
        assert_eq!(
            verdict.url.as_deref(),
            Some("https://music.yandex.ru/album/1/track/2")
        );
        assert_eq!(verdict.track.album.as_deref(), Some("ДИНАСТИЯ"));

        // Следующий снимок с той же сессией приходит без обложки — она должна
        // сохраниться, иначе Discord мигает `large_image`.
        item.position_ms = 5_000;
        first_snapshot = snapshot(item);
        resolver.on_snapshot(&first_snapshot, &config, start + Duration::from_secs(1), 2);
        let verdict = resolver.verdict(&config).expect("verdict");
        assert_eq!(
            verdict.artwork.as_deref(),
            Some("https://avatars.yandex.net/get-music-content/1/600x600")
        );
        assert_eq!(verdict.track.album.as_deref(), Some("ДИНАСТИЯ"));
    }

    #[test]
    fn local_smtc_artwork_is_not_published_to_discord() {
        let config = Config::default();
        let mut resolver = Resolver::new();
        let mut item = track(Platform::Yandex, "Song", false, 200_000);
        item.artwork_url = Some("file:///C:/Temp/Actify-rs-media/smtc-1.img".to_string());
        item.source_url = None;
        resolver.on_snapshot(&snapshot(item), &config, Instant::now(), 1);
        let verdict = resolver.verdict(&config).expect("verdict");
        assert!(
            verdict.artwork.is_none(),
            "loopback/file art must not reach Discord"
        );
    }

    #[test]
    fn new_session_refreshes_detection_time() {
        let config = Config::default();
        let start = Instant::now();
        let mut resolver = Resolver::new();
        resolver.on_snapshot(
            &snapshot(track(Platform::Spotify, "One", false, 1000)),
            &config,
            start,
            100,
        );
        assert_eq!(resolver.detected_at_ms(), 100);
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Spotify, "Two", false, 1000)),
                &config,
                start + Duration::from_secs(5),
                200
            ),
            Decision::Publish
        );
        assert_eq!(resolver.detected_at_ms(), 200);
    }

    #[test]
    fn same_session_keeps_detection_time() {
        let config = Config::default();
        let start = Instant::now();
        let mut resolver = Resolver::new();
        let item = track(Platform::Spotify, "One", false, 1000);
        resolver.on_snapshot(&snapshot(item.clone()), &config, start, 100);
        let mut advanced = item;
        advanced.position_ms = 5_000;
        resolver.on_snapshot(&snapshot(advanced), &config, start + Duration::from_secs(5), 200);
        assert_eq!(resolver.detected_at_ms(), 100);
    }

    #[test]
    fn live_platform_without_duration_is_publishable() {
        let config = Config::default();
        let mut resolver = Resolver::new();
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Twitch, "Stream", false, 0)),
                &config,
                Instant::now(),
                1
            ),
            Decision::Publish
        );
    }

    #[test]
    fn track_without_progress_is_cleared() {
        let config = Config::default();
        let mut resolver = Resolver::new();
        assert_eq!(
            resolver.on_snapshot(
                &snapshot(track(Platform::Spotify, "Song", false, 0)),
                &config,
                Instant::now(),
                1
            ),
            Decision::Clear
        );
    }
}
