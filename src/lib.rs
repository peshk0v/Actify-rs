//! Actify-rs — нативная переработка Actify на Rust.
//!
//! Оригинальный Actify: goshkow (MIT). Автор переработки: peshk0v.
//! Этап 1: бэкенд без GUI — SMTC polling, Discord IPC, конфиг, CLI.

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
pub mod version;
pub mod windows;

use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use serde::Serialize;
use tracing::{info, warn};

use ::windows::Win32::System::Console::SetConsoleCtrlHandler;
use ::windows::core::BOOL;

use crate::consts::{APP_NAME, APP_VERSION, ATTRIBUTION};
use crate::model::{MediaSnapshot, now_unix_ms};
use crate::paths::AppPaths;
use crate::presence::{Outcome, PresenceManager, default_connector};
use crate::resolver::{Decision, Resolver};

static SHUTDOWN: OnceLock<Arc<app::StopFlag>> = OnceLock::new();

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
    if args.diagnostics {
        return run_diagnostics(&loaded);
    }
    if args.once {
        return run_once(&loaded);
    }
    run_background(paths, loaded, args.hidden)
}

fn run_background(paths: AppPaths, loaded: config::LoadedConfig, hidden: bool) -> ExitCode {
    let guard = single_instance::InstanceGuard::primary();
    if !guard.is_primary() {
        info!(stage = "instance.secondary_exit", name = guard.name());
        return ExitCode::SUCCESS;
    }
    let stop = app::StopFlag::new();
    install_shutdown_handler(Arc::clone(&stop));
    if hidden {
        info!(stage = "cli.hidden");
    }
    match app::run(paths, loaded, stop) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Actify-rs: {error}");
            ExitCode::from(1)
        }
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
    let diagnostics = app::collect_diagnostics(loaded, &snapshot);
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
            manager.publish(
                &verdict.publishable_track(),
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

unsafe extern "system" fn console_ctrl_handler(_event: u32) -> BOOL {
    if let Some(stop) = SHUTDOWN.get() {
        stop.request();
    }
    BOOL(1)
}

fn install_shutdown_handler(stop: Arc<app::StopFlag>) {
    let _ = SHUTDOWN.set(stop);
    if let Err(error) = unsafe { SetConsoleCtrlHandler(Some(console_ctrl_handler), true) } {
        warn!(stage = "app.ctrl_handler_failed", error = %error);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Platform;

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
    fn platform_client_ids_are_reachable_from_cli_layer() {
        assert_eq!(Platform::Spotify.client_id(), "1534303995655622867");
    }
}
