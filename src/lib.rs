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
pub mod supervisor;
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
pub struct DetectionSummary {
    /// Шаг, на котором платформа была определена (`aumid`, `page-url`, ...).
    pub step: &'static str,
    /// `desktop`, `browser` или `unknown`.
    pub source_kind: &'static str,
    /// Совпавший AUMID/текстовый маркер.
    pub matched_marker: Option<String>,
    /// Хост URL из заголовка окна, если он был.
    pub url_host: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TrackSummary {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub platform: &'static str,
    pub platform_name: String,
    pub kind: &'static str,
    /// `SourceAppUserModelId` из SMTC.
    pub source: String,
    /// `browser:<platform>` только для реального браузера, иначе процесс/AUMID.
    pub source_group: Option<String>,
    pub aumid: String,
    pub session_key: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub paused: bool,
    pub source_url: Option<String>,
    pub art_url: Option<String>,
    /// `smtc-thumbnail`, `yandex-cover-uri`, `open-graph`, ... или `none`.
    pub art_source: &'static str,
    pub detection: DetectionSummary,
}

/// Итог разрешения обложки для диагностики.
#[derive(Debug, Serialize)]
pub struct ArtworkSummary {
    pub url: Option<String>,
    pub source: &'static str,
}

fn kind_label(kind: crate::model::MediaKind) -> &'static str {
    match kind {
        crate::model::MediaKind::Music => "music",
        crate::model::MediaKind::Video => "video",
        crate::model::MediaKind::Live => "live",
        crate::model::MediaKind::Development => "development",
    }
}

impl TrackSummary {
    pub fn from_track(track: &crate::model::Track, art: Option<&ArtworkSummary>) -> Self {
        let detection = crate::detect::detect_platform(&track.source, "");
        let local_art = track
            .artwork_url
            .as_deref()
            .filter(|value| value.starts_with("file://"));
        let (art_url, art_source) = match art.and_then(|art| art.url.clone().map(|url| (url, art.source))) {
            Some((url, source)) => (Some(url), source),
            None => (
                local_art.map(str::to_string),
                if local_art.is_some() {
                    "smtc-thumbnail"
                } else {
                    "none"
                },
            ),
        };
        Self {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            platform: track.platform.key(),
            platform_name: track
                .platform
                .display_name(crate::platform::Locale::Ru)
                .to_string(),
            kind: kind_label(track.kind),
            source: track.source.clone(),
            source_group: track.source_group.clone(),
            aumid: track.source.clone(),
            session_key: track.session_key.clone(),
            position_ms: track.position_ms,
            duration_ms: track.duration_ms,
            paused: track.paused,
            source_url: track.source_url.clone(),
            art_url,
            art_source,
            detection: DetectionSummary {
                step: detection.step.label(),
                source_kind: detection.source_kind.label(),
                matched_marker: detection.matched_marker,
                url_host: detection.url_host,
            },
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

/// Диагностика `--diagnostics` без сетевого резолва (используется тестами).
pub fn collect_diagnostics(loaded: &config::LoadedConfig, snapshot: &MediaSnapshot) -> Diagnostics {
    build_diagnostics(loaded, snapshot, None)
}

/// Диагностика с разрешением обложки текущего трека.
pub fn collect_diagnostics_live(loaded: &config::LoadedConfig, snapshot: &MediaSnapshot) -> Diagnostics {
    let art = snapshot.primary.as_ref().and_then(provider_artwork);
    build_diagnostics(loaded, snapshot, art.as_ref())
}

/// Провайдерная обложка: та же цепочка, что и для Discord (валидация включена).
fn provider_artwork(track: &crate::model::Track) -> Option<ArtworkSummary> {
    let mut resolver = crate::metadata::MetadataResolver::new();
    let resolved = resolver.resolve_blocking(track, Instant::now());
    resolved.art.map(|url| ArtworkSummary {
        url: Some(url),
        source: resolved.art_origin.label(),
    })
}

fn build_diagnostics(
    loaded: &config::LoadedConfig,
    snapshot: &MediaSnapshot,
    art: Option<&ArtworkSummary>,
) -> Diagnostics {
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
            primary: primary.map(|track| TrackSummary::from_track(track, art)),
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
    let diagnostics = collect_diagnostics_live(loaded, &snapshot);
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
    fn diagnostics_explain_yandex_music_detection_and_artwork() {
        let track = crate::model::Track {
            title: "ДИНАСТИЯ".to_string(),
            artist: "madk1d".to_string(),
            album: Some("ДИНАСТИЯ".to_string()),
            platform: Platform::Yandex,
            kind: Platform::Yandex.kind(),
            source: "ru.yandex.desktop.music_1!App".to_string(),
            source_group: Some("ru.yandex.desktop.music_1!App".to_string()),
            session_key: "session".to_string(),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: Some("file:///C:/Temp/Actify-rs-media/smtc-1.img".to_string()),
            position_ms: 1000,
            duration_ms: 200_000,
            paused: false,
            foreground: false,
            live: false,
        };
        let snapshot = MediaSnapshot {
            tracks: vec![track.clone()],
            primary: Some(track),
            captured_at_ms: 0,
            captured_at: Instant::now(),
        };
        let diagnostics = collect_diagnostics(&loaded(Config::default()), &snapshot);
        let json = serde_json::to_value(&diagnostics).expect("json");
        let primary = &json["smtc"]["primary"];
        assert_eq!(primary["platform"], "yandex");
        assert_eq!(primary["platform_name"], "Яндекс Музыка");
        assert_eq!(primary["source"], "ru.yandex.desktop.music_1!App");
        assert_eq!(primary["aumid"], "ru.yandex.desktop.music_1!App");
        assert_eq!(
            primary["source_group"], "ru.yandex.desktop.music_1!App",
            "desktop player must not be grouped as browser"
        );
        assert_eq!(primary["art_source"], "smtc-thumbnail");
        assert_eq!(primary["art_url"], "file:///C:/Temp/Actify-rs-media/smtc-1.img");
        assert_eq!(primary["detection"]["step"], "aumid");
        assert_eq!(primary["detection"]["source_kind"], "desktop");
        assert_eq!(primary["detection"]["matched_marker"], "yandex.desktop.music");
        assert_eq!(primary["kind"], "music");
    }

    #[test]
    fn platform_client_ids_are_reachable_from_cli_layer() {
        assert_eq!(Platform::Spotify.client_id(), "1534303995655622867");
    }
}
