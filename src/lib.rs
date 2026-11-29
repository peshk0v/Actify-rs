//! Actify-rs — нативная переработка Actify на Rust.
//!
//! Оригинальный Actify: goshkow (MIT). Автор переработки: peshk0v.
//! Этап 3: рабочий поток ядра (SMTC → resolver → Discord) + окно Slint, трей,
//! настройки, локализация RU/EN и экран «О программе».

pub mod app;
pub mod artwork;
pub mod browser;
pub mod cli;
pub mod config;
pub mod consts;
pub mod detect;
pub mod http;
pub mod ide;
pub mod latest;
pub mod links;
pub mod logging;
pub mod metadata;
pub mod model;
pub mod paths;
pub mod platform;
pub mod presence;
pub mod resolver;
pub mod single_instance;
pub mod ui;
pub mod updater;
pub mod version;
pub mod windows;

use std::process::ExitCode;
use std::time::Instant;

use serde::Serialize;
use tracing::{info, warn};

use crate::consts::{APP_NAME, APP_VERSION, ATTRIBUTION};
use crate::model::{MediaSnapshot, now_unix_ms};
use crate::platform::Platform;
use crate::presence::{Outcome, safe_activity_url};

pub fn run_cli() -> ExitCode {
    match cli::parse(std::env::args().skip(1)) {
        cli::Command::PrintVersion => {
            println!("{APP_VERSION}");
            ExitCode::SUCCESS
        }
        cli::Command::PrintHelp => {
            print!("{}", cli::help_text());
            ExitCode::SUCCESS
        }
        cli::Command::Run(args) => run_command(args),
    }
}

fn run_command(args: cli::CliArgs) -> ExitCode {
    let paths = match paths::resolve() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("Actify-rs: {error}");
            return ExitCode::from(1);
        }
    };
    let _guard = match logging::init(&paths.log_file, logging::level_from_env()) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!(
                "Actify-rs: не удалось открыть лог {}: {error}",
                paths.log_file.display()
            );
            None
        }
    };
    install_panic_hook();
    if !args.unknown.is_empty() {
        eprintln!("Actify-rs: неизвестные аргументы: {}", args.unknown.join(", "));
        print!("{}", cli::help_text());
        return ExitCode::from(2);
    }
    let loaded = match config::load_effective(&paths.config_file, &paths.legacy_config_file) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("Actify-rs: {error}");
            return ExitCode::from(1);
        }
    };
    if args.enable_autostart || args.disable_autostart {
        return run_autostart_toggle(loaded, args.enable_autostart);
    }
    if args.diagnostics {
        return run_diagnostics(&loaded);
    }
    if args.once {
        return run_once(&loaded);
    }
    run_gui(paths, loaded, args.hidden)
}

/// Обычный запуск: single instance, ядро в рабочем потоке, окно и трей.
fn run_gui(paths: paths::AppPaths, loaded: config::LoadedConfig, hidden: bool) -> ExitCode {
    let guard = single_instance::InstanceGuard::primary();
    if !guard.is_primary() {
        // Второй запуск: просим первичный экземпляр показать окно, как legacy `second-instance`.
        guard.request_show();
        info!(stage = "instance.secondary_exit", name = guard.name());
        return ExitCode::SUCCESS;
    }
    if hidden {
        info!(stage = "cli.hidden");
    }
    match app::run_with_ui(paths, loaded, hidden) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Actify-rs: {error}");
            ExitCode::from(1)
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Diagnostics {
    pub app: AppSummary,
    pub environment: windows::system_info::WindowsVersion,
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

/// Диагностика `--diagnostics`: версия, ОС, конфиг, SMTC, Discord.
pub fn collect_diagnostics(loaded: &config::LoadedConfig, snapshot: &MediaSnapshot) -> Diagnostics {
    let primary = snapshot.primary.as_ref();
    let session_count = windows::smtc::count_sessions();
    let client = presence::IpcClient::connect(Platform::Browser.client_id());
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
    let pipe_index = presence::available_pipe(presence::ipc::DEFAULT_PIPE_PREFIX);
    Diagnostics {
        app: AppSummary {
            name: APP_NAME,
            version: APP_VERSION,
            description: consts::APP_DESCRIPTION,
            license: consts::APP_LICENSE,
            beta: version::is_beta(APP_VERSION),
            original_author: consts::ORIGINAL_AUTHOR,
            original_repository: consts::ORIGINAL_REPOSITORY,
            fork_author: consts::FORK_AUTHOR,
            fork_repository: consts::FORK_REPOSITORY,
            attribution: ATTRIBUTION,
        },
        environment: windows::system_info::windows_version(),
        config: ConfigSummary {
            path: loaded.path.display().to_string(),
            origin: match loaded.origin {
                config::ConfigOrigin::Defaults => "defaults",
                config::ConfigOrigin::File => "file",
                config::ConfigOrigin::RecoveredCorrupt => "recovered-corrupt",
                config::ConfigOrigin::MigratedLegacy => "migrated-legacy",
            },
            schema_version: loaded.config.schema_version,
            platforms_overridden: loaded.config.platforms_enabled.len(),
            disabled_platforms: loaded
                .config
                .platforms_enabled
                .iter()
                .filter(|(_, enabled)| !**enabled)
                .filter_map(|(key, _)| Platform::from_key(key))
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

fn run_diagnostics(loaded: &config::LoadedConfig) -> ExitCode {
    let snapshot = match windows::smtc::read_once() {
        Ok(snapshot) => snapshot,
        Err(error) => {
            warn!(stage = "diagnostics.smtc_failed", error = %error);
            MediaSnapshot::empty(Instant::now(), now_unix_ms())
        }
    };
    let diagnostics = collect_diagnostics(loaded, &snapshot);
    match serde_json::to_string_pretty(&diagnostics) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Actify-rs: {error}");
            ExitCode::from(1)
        }
    }
}

/// Служебный режим установщика/деинсталлятора: изменить автозапуск и выйти.
///
/// Установщик не умеет безопасно править JSON-конфиг, поэтому вызывает
/// `actify-rs.exe --enable-autostart` уже после копирования файлов.
fn run_autostart_toggle(loaded: config::LoadedConfig, enabled: bool) -> ExitCode {
    let mut config = loaded.config;
    config.launch_at_startup = enabled;
    config.launch_in_tray_at_startup = enabled;
    if let Err(error) = config.save_atomic(&loaded.path) {
        eprintln!(
            "Actify-rs: не удалось сохранить конфиг {}: {error}",
            loaded.path.display()
        );
        return ExitCode::from(1);
    }
    let exe = windows::autostart::target_executable();
    let exe = exe.to_string_lossy();
    let hidden = enabled;
    if windows::autostart::apply(enabled, &exe, hidden) {
        info!(stage = "autostart.toggled", enabled, exe = %exe);
        ExitCode::SUCCESS
    } else {
        eprintln!("Actify-rs: не удалось изменить автозапуск для {exe}");
        ExitCode::from(1)
    }
}

#[derive(Debug, Serialize)]
struct OnceReport {
    decision: &'static str,
    snapshot: Option<MediaSnapshot>,
    error: Option<String>,
    presence: Option<OutcomeView>,
}

#[derive(Debug, Serialize)]
struct OutcomeView {
    published: bool,
    cleared: bool,
    connected: bool,
    reason: &'static str,
}

impl From<Outcome> for OutcomeView {
    fn from(outcome: Outcome) -> Self {
        Self {
            published: outcome.published,
            cleared: outcome.cleared,
            connected: outcome.connected,
            reason: outcome.reason,
        }
    }
}

fn decision_label(decision: Decision) -> &'static str {
    match decision {
        Decision::Publish => "publish",
        Decision::Clear => "clear",
        Decision::Hold => "hold",
    }
}

fn run_once(loaded: &config::LoadedConfig) -> ExitCode {
    let now = Instant::now();
    let snapshot = match windows::smtc::read_once() {
        Ok(snapshot) => snapshot,
        Err(error) => {
            let report = OnceReport {
                decision: "error",
                snapshot: None,
                error: Some(error.to_string()),
                presence: None,
            };
            return match serde_json::to_string_pretty(&report) {
                Ok(json) => {
                    println!("{json}");
                    ExitCode::from(1)
                }
                Err(_) => ExitCode::from(1),
            };
        }
    };
    let mut resolver = Resolver::new();
    let decision = resolver.on_snapshot(&snapshot, &loaded.config, now, now_unix_ms());
    let mut manager = PresenceManager::new(default_connector());
    let outcome: Option<Outcome> = match decision {
        Decision::Publish => resolver.verdict(&loaded.config).map(|verdict| {
            let mut track = verdict.track;
            track.artwork_url = verdict.artwork.and_then(|url| safe_activity_url(&url));
            track.source_url = verdict.url.and_then(|url| safe_activity_url(&url));
            manager.publish(
                &track,
                app::publish_options(&loaded.config),
                now,
                resolver.detected_at_ms(),
            )
        }),
        Decision::Clear => Some(manager.clear(now, "filtered")),
        Decision::Hold => None,
    };
    let report = OnceReport {
        decision: decision_label(decision),
        snapshot: Some(snapshot),
        error: None,
        presence: outcome.map(OutcomeView::from),
    };
    match serde_json::to_string_pretty(&report) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Actify-rs: {error}");
            ExitCode::from(1)
        }
    }
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(stage = "app.panic", message = %info);
        previous(info);
    }));
}

pub fn attribution_line() -> String {
    format!("{APP_NAME} {APP_VERSION} — {ATTRIBUTION}")
}

use crate::presence::{PresenceManager, default_connector};
use crate::resolver::{Decision, Resolver};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigOrigin, LoadedConfig};
    use std::path::PathBuf;

    fn loaded(config: Config) -> LoadedConfig {
        LoadedConfig {
            config,
            origin: ConfigOrigin::File,
            path: PathBuf::from(r"C:\Users\user\AppData\Roaming\Actify-rs\config.json"),
        }
    }

    #[test]
    fn attribution_line_mentions_both_authors() {
        let line = attribution_line();
        assert!(line.contains("Actify-rs"));
        assert!(line.contains("goshkow"));
        assert!(line.contains("MIT"));
    }

    #[test]
    fn decision_labels_are_stable() {
        assert_eq!(decision_label(Decision::Publish), "publish");
        assert_eq!(decision_label(Decision::Clear), "clear");
        assert_eq!(decision_label(Decision::Hold), "hold");
    }

    #[test]
    fn outcome_view_mirrors_outcome() {
        let outcome = Outcome {
            published: true,
            cleared: false,
            connected: true,
            reason: "published",
        };
        let view = OutcomeView::from(outcome);
        assert!(view.published);
        assert!(!view.cleared);
        assert_eq!(view.reason, "published");
    }

    #[test]
    fn once_report_serializes_decision() {
        let report = OnceReport {
            decision: "hold",
            snapshot: Some(MediaSnapshot::empty(Instant::now(), 0)),
            error: None,
            presence: None,
        };
        let json = serde_json::to_value(&report).expect("json");
        assert_eq!(json["decision"], "hold");
        assert!(json["snapshot"]["primary"].is_null());
        assert!(json["snapshot"].get("captured_at").is_none());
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
    fn platform_client_ids_are_reachable_from_cli_layer() {
        assert_eq!(Platform::Spotify.client_id(), "1534303995655622867");
    }
}
