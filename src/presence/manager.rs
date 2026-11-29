use std::time::{Duration, Instant};

use serde_json::Value;
use tracing::{debug, info, warn};

use crate::consts::{DISCORD_RECONNECT_INTERVAL, RATE_LIMIT_WINDOW};
use crate::model::Track;

/// Интервал проверки наличия pipe Discord, пока активность не публикуется.
const DISCORD_PROBE_INTERVAL: Duration = Duration::from_secs(2);

use super::ipc::{DiscordIpc, IpcError, IpcEvent};
use super::payload::{self, ButtonPolicy, PresenceInput};
use super::rate_limit::RateLimiter;
use super::rules;

pub trait DiscordTransport: Send {
    fn set_activity(&mut self, activity: &Value) -> Result<(), IpcError>;
    fn clear_activity(&mut self) -> Result<(), IpcError>;
    fn poll(&mut self) -> Result<(), IpcError>;
    fn is_open(&self) -> bool;
}

impl DiscordTransport for DiscordIpc {
    fn set_activity(&mut self, activity: &Value) -> Result<(), IpcError> {
        DiscordIpc::set_activity(self, activity)
    }

    fn clear_activity(&mut self) -> Result<(), IpcError> {
        DiscordIpc::clear_activity(self)
    }

    fn poll(&mut self) -> Result<(), IpcError> {
        for event in DiscordIpc::poll(self)? {
            if matches!(event, IpcEvent::Closed) {
                return Err(IpcError::Closed);
            }
        }
        Ok(())
    }

    fn is_open(&self) -> bool {
        DiscordIpc::is_open(self)
    }
}

pub type Connector = Box<dyn Fn(&str) -> Result<Box<dyn DiscordTransport>, IpcError> + Send>;

pub fn default_connector() -> Connector {
    Box::new(|client_id: &str| {
        let client = DiscordIpc::connect(client_id)?;
        Ok(Box::new(client) as Box<dyn DiscordTransport>)
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PublishOptions {
    pub show_paused: bool,
    pub buttons: ButtonPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscordStatus {
    pub connected: bool,
    pub client_id: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub published: bool,
    pub cleared: bool,
    pub connected: bool,
    pub reason: &'static str,
}

impl Outcome {
    fn idle(connected: bool, reason: &'static str) -> Self {
        Self {
            published: false,
            cleared: false,
            connected,
            reason,
        }
    }
}

pub struct PresenceManager {
    connector: Connector,
    client: Option<Box<dyn DiscordTransport>>,
    client_id: Option<String>,
    signature: String,
    retry_attempt: usize,
    next_attempt_at: Option<Instant>,
    checked_at: Option<Instant>,
    probed_at: Option<Instant>,
    pipe_present: bool,
    discord_missing: bool,
    status: DiscordStatus,
    rate: RateLimiter,
    tracked_track: Option<Track>,
    detected_at_ms: u64,
}

impl Default for PresenceManager {
    fn default() -> Self {
        Self::new(default_connector())
    }
}

impl PresenceManager {
    pub fn new(connector: Connector) -> Self {
        Self {
            connector,
            client: None,
            client_id: None,
            signature: String::new(),
            retry_attempt: 0,
            next_attempt_at: None,
            checked_at: None,
            probed_at: None,
            pipe_present: false,
            discord_missing: false,
            status: DiscordStatus::default(),
            rate: RateLimiter::new(),
            tracked_track: None,
            detected_at_ms: 0,
        }
    }

    pub fn status(&self) -> &DiscordStatus {
        &self.status
    }

    pub fn is_connected(&self) -> bool {
        self.client.is_some()
    }

    pub fn active_client_id(&self) -> Option<&str> {
        self.client_id.as_deref()
    }

    pub fn signature(&self) -> &str {
        &self.signature
    }

    pub fn retry_attempt(&self) -> usize {
        self.retry_attempt
    }

    pub fn discord_missing(&self) -> bool {
        self.discord_missing
    }

    pub fn tracked_platform(&self) -> Option<crate::platform::Platform> {
        self.tracked_track.as_ref().map(|track| track.platform)
    }

    pub fn next_retry_in(&self, now: Instant) -> Option<Duration> {
        self.next_attempt_at.map(|at| at.saturating_duration_since(now))
    }

    /// Запущен ли Discord: проверяет наличие pipe, даже когда активность не публикуется.
    ///
    /// `is_connected` отвечает «есть ли открытое соединение», а окну нужно знать
    /// просто «есть ли Discord рядом» — иначе при пустом плеере статус вечно
    /// висит в «Discord недоступен».
    pub fn discord_available(&mut self, now: Instant, probe: impl Fn() -> bool) -> bool {
        if self.is_connected() {
            return true;
        }
        if let Some(probed) = self.probed_at
            && now.duration_since(probed) < DISCORD_PROBE_INTERVAL
        {
            return self.pipe_present;
        }
        self.probed_at = Some(now);
        self.pipe_present = probe();
        self.pipe_present
    }

    fn mark_disconnected(&mut self, reason: &str) {
        self.client = None;
        self.client_id = None;
        self.signature.clear();
        self.status.connected = false;
        self.status.client_id = None;
        self.status.last_error = Some(reason.to_string());
        warn!(stage = "discord.disconnected", reason);
    }

    fn mark_connected(&mut self, client_id: &str) {
        self.status.connected = true;
        self.status.client_id = Some(client_id.to_string());
        self.status.last_error = None;
        self.retry_attempt = 0;
        self.next_attempt_at = None;
        self.discord_missing = false;
    }

    fn ensure_client(&mut self, client_id: &str, now: Instant) -> bool {
        if self.client.is_some() && self.client_id.as_deref() == Some(client_id) {
            return true;
        }
        self.drop_client();
        if self.discord_missing {
            if let Some(checked) = self.checked_at {
                if now < checked + DISCORD_RECONNECT_INTERVAL {
                    return false;
                }
            }
        }
        self.checked_at = Some(now);
        match (self.connector)(client_id) {
            Ok(client) => {
                info!(stage = "discord.connected", client_id);
                self.client = Some(client);
                self.client_id = Some(client_id.to_string());
                self.signature.clear();
                self.mark_connected(client_id);
                true
            }
            Err(error) => {
                self.discord_missing = matches!(error, IpcError::NotRunning);
                self.status.connected = false;
                self.status.client_id = None;
                self.status.last_error = Some(error.to_string());
                debug!(stage = "discord.connect_failed", client_id, error = %error);
                false
            }
        }
    }

    fn drop_client(&mut self) {
        if let Some(mut client) = self.client.take() {
            if client.is_open() {
                let _ = client.clear_activity();
            }
        }
        self.client_id = None;
        self.signature.clear();
    }

    pub fn publish(
        &mut self,
        track: &Track,
        options: PublishOptions,
        now: Instant,
        detected_at_ms: u64,
    ) -> Outcome {
        self.tracked_track = Some(track.clone());
        self.detected_at_ms = detected_at_ms;
        if !self.rate.allow(now, RATE_LIMIT_WINDOW) {
            debug!(stage = "discord.rate_limited", platform = track.platform.key());
            return Outcome::idle(self.is_connected(), "rate_limited");
        }
        let client_id = rules::client_id_for(track);
        if !self.ensure_client(client_id, now) {
            self.schedule_retry(now);
            return Outcome::idle(false, "connect_failed");
        }
        let details = payload::details_text_for(track);
        let artwork = track.artwork_url.as_deref();
        let url = track.source_url.as_deref();
        let signature = rules::presence_signature(track, &details, artwork, url);
        if signature == self.signature {
            return Outcome::idle(true, "deduplicated");
        }
        let activity = payload::build_activity_value(&PresenceInput {
            track,
            now_ms: crate::model::now_unix_ms(),
            detected_at_ms,
            details_text: &details,
            artwork_url: artwork,
            activity_url: url,
            buttons: options.buttons,
        });
        debug!(
            stage = "discord.dispatch",
            title = %track.title,
            platform = track.platform.key(),
            paused = track.paused,
            public_art = artwork.is_some(),
        );
        let Some(client) = self.client.as_mut() else {
            return Outcome::idle(false, "connect_failed");
        };
        match client.set_activity(&activity) {
            Ok(()) => {
                self.signature = signature;
                self.retry_attempt = 0;
                self.next_attempt_at = None;
                self.rate.record(now, RATE_LIMIT_WINDOW);
                Outcome {
                    published: true,
                    cleared: false,
                    connected: true,
                    reason: "published",
                }
            }
            Err(error) => {
                warn!(stage = "discord.dispatch_error", error = %error, title = %track.title);
                self.after_failure(now, &error);
                Outcome::idle(self.is_connected(), "dispatch_failed")
            }
        }
    }

    pub fn clear(&mut self, now: Instant, reason: &str) -> Outcome {
        self.tracked_track = None;
        let Some(client) = self.client.as_mut() else {
            self.signature.clear();
            return Outcome::idle(false, "not_connected");
        };
        if self.signature.is_empty() {
            return Outcome::idle(true, "noop");
        }
        match client.clear_activity() {
            Ok(()) => {
                debug!(stage = "discord.cleared", reason);
                self.signature.clear();
                Outcome {
                    published: false,
                    cleared: true,
                    connected: true,
                    reason: "cleared",
                }
            }
            Err(error) => {
                warn!(stage = "discord.clear_failed", error = %error, reason);
                self.after_failure(now, &error);
                Outcome::idle(self.is_connected(), "dispatch_failed")
            }
        }
    }

    pub fn tick(&mut self, now: Instant, options: PublishOptions) -> Option<Outcome> {
        if let Some(client) = self.client.as_mut() {
            if let Err(error) = client.poll() {
                warn!(stage = "discord.connection_lost", error = %error);
                self.mark_disconnected("соединение закрыто");
                self.schedule_retry(now);
            }
        }
        let due = self.next_attempt_at.is_some_and(|at| now >= at);
        if !due {
            return None;
        }
        self.next_attempt_at = None;
        let track = self.tracked_track.clone()?;
        if !track.carries_media_progress() || (track.paused && !options.show_paused) {
            return None;
        }
        debug!(stage = "discord.retry", attempt = self.retry_attempt + 1);
        Some(self.publish(&track, options, now, self.detected_at_ms))
    }

    fn schedule_retry(&mut self, now: Instant) {
        if self.next_attempt_at.is_some() {
            return;
        }
        match rules::retry_delay(self.retry_attempt) {
            Some(delay) => {
                self.retry_attempt += 1;
                self.next_attempt_at = Some(now + delay);
                debug!(
                    stage = "discord.retry_scheduled",
                    attempt = self.retry_attempt,
                    delay_ms = delay.as_millis() as u64
                );
            }
            None => debug!(stage = "discord.retry_exhausted"),
        }
    }

    fn after_failure(&mut self, now: Instant, error: &IpcError) {
        if matches!(error, IpcError::Rejected(_)) {
            self.mark_busy(now, Duration::from_secs(1));
        } else {
            self.mark_disconnected(&error.to_string());
        }
        self.schedule_retry(now);
    }

    fn mark_busy(&mut self, now: Instant, credit: Duration) {
        let until = now + credit;
        if self.next_attempt_at.is_none_or(|current| current < until) {
            self.next_attempt_at = Some(until);
        }
    }

    pub fn shutdown(&mut self) {
        self.drop_client();
        self.status.connected = false;
        self.status.client_id = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Platform;
    use std::sync::{Arc, Mutex};

    struct FakeDiscord {
        open: bool,
        fail_next: Option<IpcError>,
        activities: Vec<Value>,
        clears: usize,
    }

    impl FakeDiscord {
        fn new() -> Self {
            Self {
                open: true,
                fail_next: None,
                activities: Vec::new(),
                clears: 0,
            }
        }
    }

    impl DiscordTransport for FakeDiscord {
        fn set_activity(&mut self, activity: &Value) -> Result<(), IpcError> {
            if let Some(error) = self.fail_next.take() {
                return Err(error);
            }
            self.activities.push(activity.clone());
            Ok(())
        }

        fn clear_activity(&mut self) -> Result<(), IpcError> {
            self.clears += 1;
            Ok(())
        }

        fn poll(&mut self) -> Result<(), IpcError> {
            Ok(())
        }

        fn is_open(&self) -> bool {
            self.open
        }
    }

    fn connector_with(
        connects: Arc<Mutex<Vec<String>>>,
        behaviour: impl Fn(&str) -> Result<Box<dyn DiscordTransport>, IpcError> + Send + 'static,
    ) -> Connector {
        Box::new(move |client_id: &str| {
            connects.lock().expect("lock").push(client_id.to_string());
            behaviour(client_id)
        })
    }

    fn ok_connector() -> (Connector, Arc<Mutex<Vec<String>>>) {
        let connects = Arc::new(Mutex::new(Vec::new()));
        let connector = connector_with(Arc::clone(&connects), |_| {
            Ok(Box::new(FakeDiscord::new()) as Box<dyn DiscordTransport>)
        });
        (connector, connects)
    }

    fn track(platform: Platform, paused: bool, duration_ms: u64) -> Track {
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
            position_ms: 0,
            duration_ms,
            paused,
            foreground: false,
            live: platform.is_live(),
        }
    }

    fn publish(manager: &mut PresenceManager, item: &Track, now: Instant) -> Outcome {
        manager.publish(item, PublishOptions::default(), now, 0)
    }

    #[test]
    fn publishes_and_dedupes_repeated_payloads() {
        let (connector, connects) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        let item = track(Platform::Spotify, false, 1000);
        let now = Instant::now();
        let first = publish(&mut manager, &item, now);
        assert!(first.published);
        assert_eq!(first.reason, "published");
        assert!(manager.is_connected());
        assert_eq!(manager.active_client_id(), Some(Platform::Spotify.client_id()));
        assert_eq!(connects.lock().expect("lock").len(), 1);
        let second = publish(&mut manager, &item, now + Duration::from_millis(350));
        assert_eq!(second.reason, "deduplicated");
        assert!(!second.published);
    }

    #[test]
    fn rate_limiter_stops_bursts_after_five_updates() {
        let (connector, _) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        let start = Instant::now();
        for index in 0..8 {
            let mut item = track(Platform::Spotify, false, 1000);
            item.session_key = format!("session-{index}");
            let outcome = publish(&mut manager, &item, start + Duration::from_millis(index));
            if index >= 5 {
                assert_eq!(outcome.reason, "rate_limited");
            }
        }
        assert_eq!(manager.rate.len(), 5);
    }

    #[test]
    fn missing_discord_does_not_panic_and_backs_off() {
        let attempts = Arc::new(Mutex::new(0usize));
        let counter = Arc::clone(&attempts);
        let connector = connector_with(Arc::new(Mutex::new(Vec::new())), move |_| {
            *counter.lock().expect("lock") += 1;
            Err(IpcError::NotRunning)
        });
        let mut manager = PresenceManager::new(connector);
        let item = track(Platform::Spotify, false, 1000);
        let now = Instant::now();
        let outcome = publish(&mut manager, &item, now);
        assert_eq!(outcome.reason, "connect_failed");
        assert!(manager.discord_missing());
        assert!(!manager.is_connected());
        assert_eq!(manager.retry_attempt(), 1);
        assert_eq!(manager.next_retry_in(now), Some(Duration::from_millis(350)));
        let retried = manager.tick(now + Duration::from_secs(6), PublishOptions::default());
        assert!(retried.is_some());
        assert_eq!(*attempts.lock().expect("lock"), 2);
        assert_eq!(manager.retry_attempt(), 2);
    }

    #[test]
    fn missing_discord_skips_reconnect_attempts_for_five_seconds() {
        let attempts = Arc::new(Mutex::new(0usize));
        let counter = Arc::clone(&attempts);
        let connector = connector_with(Arc::new(Mutex::new(Vec::new())), move |_| {
            *counter.lock().expect("lock") += 1;
            Err(IpcError::NotRunning)
        });
        let mut manager = PresenceManager::new(connector);
        let start = Instant::now();
        publish(&mut manager, &track(Platform::Spotify, false, 1000), start);
        publish(
            &mut manager,
            &track(Platform::Yandex, false, 1000),
            start + Duration::from_secs(1),
        );
        assert_eq!(*attempts.lock().expect("lock"), 1);
        publish(
            &mut manager,
            &track(Platform::Yandex, false, 1000),
            start + Duration::from_secs(6),
        );
        assert_eq!(*attempts.lock().expect("lock"), 2);
    }

    #[test]
    fn clearing_track_sends_clear_and_forgets_signature() {
        let (connector, _) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        let now = Instant::now();
        publish(&mut manager, &track(Platform::Spotify, false, 1000), now);
        let outcome = manager.clear(now + Duration::from_secs(1), "platform_disabled");
        assert!(outcome.cleared);
        assert!(manager.signature().is_empty());
        let repeated = manager.clear(now + Duration::from_secs(2), "platform_disabled");
        assert_eq!(repeated.reason, "noop");
    }

    #[test]
    fn discord_available_probes_the_pipe_and_throttles_checks() {
        let connector = connector_with(Arc::new(Mutex::new(Vec::new())), |_| Err(IpcError::NotRunning));
        let mut manager = PresenceManager::new(connector);
        let start = Instant::now();
        let calls = Arc::new(Mutex::new(0usize));
        let counter = Arc::clone(&calls);
        let probe = move |found: bool| {
            *counter.lock().expect("lock") += 1;
            found
        };
        assert!(!manager.discord_available(start, || probe(false)));
        // В пределах интервала повторного опроса нет, но ответ берётся из кэша.
        assert!(!manager.discord_available(start + Duration::from_millis(500), || probe(true)));
        assert_eq!(*calls.lock().expect("lock"), 1);
        assert!(manager.discord_available(start + DISCORD_PROBE_INTERVAL, || probe(true)));
        assert_eq!(*calls.lock().expect("lock"), 2);
    }

    #[test]
    fn connected_presence_is_available_without_probing() {
        let (connector, _) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        let track = track(Platform::Browser, false, 120_000);
        manager.publish(&track, PublishOptions::default(), Instant::now(), 0);
        assert!(manager.is_connected());
        assert!(manager.discord_available(Instant::now(), || panic!("pipe проверять не нужно")));
    }

    #[test]
    fn clearing_without_connection_is_safe() {
        let connector = connector_with(Arc::new(Mutex::new(Vec::new())), |_| Err(IpcError::NotRunning));
        let mut manager = PresenceManager::new(connector);
        let outcome = manager.clear(Instant::now(), "no_media");
        assert_eq!(outcome.reason, "not_connected");
        assert!(!outcome.cleared);
    }

    #[test]
    fn transport_failure_resets_signature_and_schedules_retry() {
        let connector = connector_with(Arc::new(Mutex::new(Vec::new())), |_| {
            let mut client = FakeDiscord::new();
            client.fail_next = Some(IpcError::Closed);
            Ok(Box::new(client) as Box<dyn DiscordTransport>)
        });
        let mut manager = PresenceManager::new(connector);
        let now = Instant::now();
        let outcome = publish(&mut manager, &track(Platform::Spotify, false, 1000), now);
        assert_eq!(outcome.reason, "dispatch_failed");
        assert!(!manager.is_connected());
        assert!(manager.signature().is_empty());
        assert_eq!(manager.retry_attempt(), 1);
    }

    #[test]
    fn rejected_activity_is_retried_after_one_second() {
        let connector = connector_with(Arc::new(Mutex::new(Vec::new())), |_| {
            let mut client = FakeDiscord::new();
            client.fail_next = Some(IpcError::Rejected("rate limited".to_string()));
            Ok(Box::new(client) as Box<dyn DiscordTransport>)
        });
        let mut manager = PresenceManager::new(connector);
        let now = Instant::now();
        let outcome = publish(&mut manager, &track(Platform::Spotify, false, 1000), now);
        assert_eq!(outcome.reason, "dispatch_failed");
        assert!(manager.is_connected(), "rejected payload keeps the pipe");
        assert_eq!(manager.next_retry_in(now), Some(Duration::from_secs(1)));
    }

    #[test]
    fn reconnects_after_connection_loss() {
        let (connector, connects) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        let now = Instant::now();
        publish(&mut manager, &track(Platform::Spotify, false, 1000), now);
        manager.mark_disconnected("test");
        assert!(!manager.is_connected());
        let outcome = publish(
            &mut manager,
            &track(Platform::Spotify, false, 1000),
            now + Duration::from_secs(1),
        );
        assert!(outcome.published);
        assert_eq!(connects.lock().expect("lock").len(), 2);
    }

    #[test]
    fn switching_platform_reconnects_with_new_client_id() {
        let (connector, connects) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        let now = Instant::now();
        publish(&mut manager, &track(Platform::Spotify, false, 1000), now);
        publish(
            &mut manager,
            &track(Platform::Kick, false, 0),
            now + Duration::from_secs(1),
        );
        let ids = connects.lock().expect("lock").clone();
        assert_eq!(
            ids,
            vec![
                Platform::Spotify.client_id().to_string(),
                Platform::Kick.client_id().to_string()
            ]
        );
    }

    #[test]
    fn shutdown_releases_the_connection() {
        let (connector, _) = ok_connector();
        let mut manager = PresenceManager::new(connector);
        publish(&mut manager, &track(Platform::Kick, false, 0), Instant::now());
        manager.shutdown();
        assert!(!manager.is_connected());
        assert!(manager.active_client_id().is_none());
        assert!(!manager.status().connected);
    }
}
