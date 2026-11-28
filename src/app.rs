use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ::windows::Win32::System::Console::SetConsoleCtrlHandler;
use ::windows::core::BOOL;
use serde::Serialize;
use tracing::{info, warn};

use crate::consts::{APP_NAME, APP_VERSION, ATTRIBUTION};
use crate::latest::{Latest, Waited};
use crate::model::{MediaSnapshot, now_unix_ms};
use crate::paths::AppPaths;
use crate::presence::payload::{ButtonPolicy, safe_activity_url};
use crate::presence::{IpcError, Outcome, PresenceManager, PublishOptions, default_connector};
use crate::resolver::{Decision, Resolver};
use crate::version::is_beta;
use crate::windows::smtc::{self, PollerWatchdog};
use crate::windows::system_info;

pub struct StopFlag {
    flag: AtomicBool,
}

impl StopFlag {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            flag: AtomicBool::new(false),
        })
    }

    pub fn request(&self) {
        self.flag.store(true, Ordering::Relaxed);
    }

    pub fn is_set(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Serialize)]
pub struct Diagnostics {
    pub app: AppSummary,
    pub environment: system_info::WindowsVersion,
    pub config: ConfigSummary,
    pub smtc: SmtcSummary,
    pub discord: DiscordSummary,
    pub presence: DiscordStatusView,
}

#[derive(Debug, Serialize)]
pub struct AppSummary {
    pub name: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    pub license: &'static str,
    pub beta: bool,
    pub original_author: &'static str,
    pub original_repository: &'static str,
    pub fork_author: &'static str,
    pub fork_repository: &'static str,
    pub attribution: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ConfigSummary {
    pub path: String,
    pub origin: &'static str,
    pub schema_version: u32,
    pub platforms_overridden: usize,
    pub disabled_platforms: Vec<&'static str>,
    pub show_paused_track: bool,
    pub blocked_domains: usize,
    pub hidden_activities: usize,
}

#[derive(Debug, Serialize)]
pub struct SmtcSummary {
    pub sessions: Option<usize>,
    pub error: Option<String>,
    pub primary: Option<TrackSummary>,
}

#[derive(Debug, Serialize)]
pub struct TrackSummary {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub platform: &'static str,
    pub session_key: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub paused: bool,
}

impl From<&crate::model::Track> for TrackSummary {
    fn from(track: &crate::model::Track) -> Self {
        Self {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            platform: track.platform.key(),
            session_key: track.session_key.clone(),
            position_ms: track.position_ms,
            duration_ms: track.duration_ms,
            paused: track.paused,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DiscordSummary {
    pub pipe_present: bool,
    pub pipe_index: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct DiscordStatusView {
    pub connected: bool,
    pub client_id: Option<String>,
    pub last_error: Option<String>,
}

impl From<&crate::presence::DiscordStatus> for DiscordStatusView {
    fn from(status: &crate::presence::DiscordStatus) -> Self {
        Self {
            connected: status.connected,
            client_id: status.client_id.clone(),
            last_error: status.last_error.clone(),
        }
    }
}

pub fn collect_diagnostics(loaded: &crate::config::LoadedConfig, snapshot: &MediaSnapshot) -> Diagnostics {
    let primary = snapshot.primary.as_ref();
    let session_count = smtc::count_sessions();
    let client = crate::presence::IpcClient::connect(crate::platform::Platform::Browser.client_id());
    let presence = match client {
        Ok(scoped) => DiscordStatusView {
            connected: true,
            client_id: Some(scoped.client_id().to_string()),
            last_error: None,
        },
        Err(error) => DiscordStatusView {
            connected: false,
            client_id: None,
            last_error: Some(error.to_string()),
        },
    };
    let pipe_index = crate::presence::available_pipe(crate::presence::ipc::DEFAULT_PIPE_PREFIX);
    Diagnostics {
        app: AppSummary {
            name: APP_NAME,
            version: APP_VERSION,
            description: crate::consts::APP_DESCRIPTION,
            license: crate::consts::APP_LICENSE,
            beta: is_beta(APP_VERSION),
            original_author: crate::consts::ORIGINAL_AUTHOR,
            original_repository: crate::consts::ORIGINAL_REPOSITORY,
            fork_author: crate::consts::FORK_AUTHOR,
            fork_repository: crate::consts::FORK_REPOSITORY,
            attribution: ATTRIBUTION,
        },
        environment: system_info::windows_version(),
        config: ConfigSummary {
            path: loaded.path.display().to_string(),
            origin: match loaded.origin {
                crate::config::ConfigOrigin::Defaults => "defaults",
                crate::config::ConfigOrigin::File => "file",
                crate::config::ConfigOrigin::RecoveredCorrupt => "recovered-corrupt",
                crate::config::ConfigOrigin::MigratedLegacy => "migrated-legacy",
            },
            schema_version: loaded.config.schema_version,
            platforms_overridden: loaded.config.platforms_enabled.len(),
            disabled_platforms: loaded
                .config
                .platforms_enabled
                .iter()
                .filter(|(key, enabled)| !**enabled && crate::platform::Platform::from_key(key).is_some())
                .filter_map(|(key, _)| crate::platform::Platform::from_key(key))
                .map(|platform| platform.key())
                .collect(),
            show_paused_track: loaded.config.show_paused_track,
            blocked_domains: loaded.config.blocked_domains.len(),
            hidden_activities: loaded.config.hidden_activities.len(),
        },
        smtc: SmtcSummary {
            sessions: session_count.as_ref().ok().copied(),
            error: session_count.err().map(|error| error.to_string()),
            primary: primary.map(TrackSummary::from),
        },
        discord: DiscordSummary {
            pipe_present: pipe_index.is_some(),
            pipe_index,
        },
        presence,
    }
}

pub fn publish_options(config: &crate::config::Config) -> PublishOptions {
    PublishOptions {
        show_paused: config.show_paused_track,
        buttons: ButtonPolicy {
            listen: config.show_listen_button,
            watch: config.show_watch_button,
            share_actify: config.share_actify,
        },
    }
}

struct Runtime {
    presence: PresenceManager,
}

impl Runtime {
    fn new() -> Self {
        Self {
            presence: PresenceManager::new(default_connector()),
        }
    }

    fn apply(
        &mut self,
        resolver: &Resolver,
        config: &crate::config::Config,
        decision: Decision,
        now: Instant,
    ) -> Option<Outcome> {
        match decision {
            Decision::Publish => {
                let verdict = resolver.verdict(config)?;
                let mut track = verdict.track;
                track.artwork_url = verdict.artwork.and_then(|url| safe_activity_url(&url));
                track.source_url = verdict.url.and_then(|url| safe_activity_url(&url));
                Some(
                    self.presence
                        .publish(&track, publish_options(config), now, resolver.detected_at_ms()),
                )
            }
            Decision::Clear => Some(self.presence.clear(now, "filtered")),
            Decision::Hold => None,
        }
    }
}

pub fn run(paths: AppPaths, loaded: crate::config::LoadedConfig, stop: Arc<StopFlag>) -> Result<(), String> {
    if loaded.origin != crate::config::ConfigOrigin::File {
        if let Err(error) = loaded.config.save_atomic(&loaded.path) {
            warn!(stage = "config.save_failed", error = %error);
        }
    }
    if let Err(error) = paths.ensure_directories() {
        warn!(stage = "paths.create_failed", error = %error);
    }
    let config = Arc::new(Mutex::new(loaded.config.clone()));
    let mut slot = Arc::new(Latest::<MediaSnapshot>::new());
    let mut poller = smtc::spawn(Arc::clone(&slot));
    let mut watchdog = PollerWatchdog::new(poller.heartbeat());
    let mut resolver = Resolver::new();
    let mut runtime = Runtime::new();
    let mut seen_version = slot.version();
    info!(stage = "app.started", version = APP_VERSION, path = %loaded.path.display());

    while !stop.is_set() {
        let now = Instant::now();
        let settings = config.lock().map(|guard| guard.clone()).unwrap_or_default();
        match slot.wait_after(seen_version, Duration::from_millis(200)) {
            Waited::Fresh(tick) => {
                seen_version = tick.version;
                let decision = resolver.on_snapshot(&tick.value, &settings, now, now_unix_ms());
                runtime.apply(&resolver, &settings, decision, now);
            }
            Waited::Timeout => {}
            Waited::Closed => break,
        }
        let decision = resolver.on_tick(&settings, now);
        runtime.apply(&resolver, &settings, decision, now);
        let tricks = runtime.presence.tick(now, publish_options(&settings));
        if let Some(outcome) = tricks {
            if outcome.reason == "connect_failed" {
                debug_once(&mut resolver);
            }
        }
        if watchdog.stalled(now) && !stop.is_set() {
            warn!(stage = "smtc.poller_stalled");
            poller.stop();
            slot = Arc::new(Latest::<MediaSnapshot>::new());
            poller = smtc::spawn(Arc::clone(&slot));
            watchdog = PollerWatchdog::new(poller.heartbeat());
            seen_version = slot.version();
            resolver.reset();
            runtime.presence.clear(now, "smtc_restarted");
        }
    }

    runtime.presence.shutdown();
    poller.stop();
    info!(stage = "app.stopped");
    Ok(())
}

fn debug_once(_resolver: &mut Resolver) {}

pub fn install_stop_on_ctrl(stop: Arc<StopFlag>) {
    unsafe extern "system" fn handler(_event: u32) -> BOOL {
        BOOL(1)
    }
    let _ = stop;
    let _ = unsafe { SetConsoleCtrlHandler(Some(handler), true) };
}

pub fn presence_error_is_missing_discord(error: &IpcError) -> bool {
    matches!(error, IpcError::NotRunning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigOrigin, LoadedConfig};
    use crate::model::Track;
    use crate::platform::Platform;
    use std::path::PathBuf;

    fn loaded(config: Config) -> LoadedConfig {
        LoadedConfig {
            config,
            origin: ConfigOrigin::File,
            path: PathBuf::from(r"C:\Users\user\AppData\Roaming\Actify-rs\config.json"),
        }
    }

    fn track() -> Track {
        Track {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: Some("Album".to_string()),
            platform: Platform::Spotify,
            kind: Platform::Spotify.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: "session".to_string(),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms: 0,
            duration_ms: 1000,
            paused: false,
            foreground: false,
            live: false,
        }
    }

    #[test]
    fn diagnostics_serialize_app_attribution() {
        let diagnostics = collect_diagnostics(
            &loaded(Config::default()),
            &MediaSnapshot::empty(Instant::now(), 0),
        );
        let json = serde_json::to_value(&diagnostics).expect("json");
        assert_eq!(json["app"]["name"], "Actify-rs");
        assert_eq!(json["app"]["original_author"], "goshkow");
        assert_eq!(json["app"]["fork_author"], "peshk0v");
        assert_eq!(json["app"]["license"], "MIT");
        assert_eq!(json["config"]["schema_version"], 1);
        assert!(
            json["app"]["attribution"]
                .as_str()
                .is_some_and(|value| value.contains("goshkow"))
        );
    }

    #[test]
    fn diagnostics_report_primary_track() {
        let item = track();
        let snapshot = MediaSnapshot {
            tracks: vec![item.clone()],
            primary: Some(item),
            captured_at_ms: 0,
            captured_at: Instant::now(),
        };
        let diagnostics = collect_diagnostics(&loaded(Config::default()), &snapshot);
        let summary = diagnostics.smtc.primary.expect("primary");
        assert_eq!(summary.platform, "spotify");
        assert_eq!(summary.title, "Song");
        assert!(!summary.paused);
    }

    #[test]
    fn diagnostics_list_disabled_platforms() {
        let mut config = Config::default();
        config.set_platform_enabled(Platform::Kick, false);
        config.set_platform_enabled(Platform::Yandex, false);
        let diagnostics = collect_diagnostics(&loaded(config), &MediaSnapshot::empty(Instant::now(), 0));
        let mut disabled = diagnostics.config.disabled_platforms.clone();
        disabled.sort_unstable();
        assert_eq!(disabled, vec!["kick", "yandex"]);
    }

    #[test]
    fn stop_flag_toggles_atomically() {
        let stop = StopFlag::new();
        assert!(!stop.is_set());
        stop.request();
        assert!(stop.is_set());
    }

    #[test]
    fn publish_options_follow_config() {
        let config = Config {
            show_paused_track: true,
            show_listen_button: false,
            show_watch_button: false,
            share_actify: false,
            ..Config::default()
        };
        let options = publish_options(&config);
        assert!(options.show_paused);
        assert!(!options.buttons.listen);
        assert!(!options.buttons.watch);
        assert!(!options.buttons.share_actify);
    }

    #[test]
    fn missing_discord_error_is_recognised() {
        assert!(presence_error_is_missing_discord(&IpcError::NotRunning));
        assert!(!presence_error_is_missing_discord(&IpcError::Timeout));
    }
}
