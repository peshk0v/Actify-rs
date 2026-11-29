//! Окно Slint, трей, коллбеки и связь с ядром.
//!
//! Порядок старта повторяет `main.cjs`:
//! 1. ядро (SMTC-поллер, Discord, метаданные) живёт в отдельном потоке;
//! 2. окно получает конфиг, строки и платформы из ядра;
//! 3. трей создаётся на главном потоке рядом с event loop Slint;
//! 4. `--hidden` или `launchInTrayAtStartup` оставляют окно скрытым;
//! 5. закрытие окна при `minimizeToTray` прячет его, а не завершает процесс.
//!
//! UI не выполняет сетевых вызовов: коллбеки только отправляют [`CommandEvent`]
//! в mpsc-канал, а скачивание обложек и проверка обновлений идут в ядре.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Timer, TimerMode};
use tracing::{info, warn};

use crate::config::Config;
use crate::ui::command::CommandEvent;
use crate::ui::dispatch;
use crate::ui::strings::Locale;
use crate::ui::{self, App};
use crate::windows::tray::{self, Tray, TrayAction};

/// Интервал прогресс-тикера (legacy: 250 мс).
pub const TICK_INTERVAL_MS: u64 = 250;
/// Как часто опрашивать очередь трея.
const TRAY_POLL_MS: u64 = 100;

/// Что нужно вызывающему после закрытия UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiExit {
    pub quit_requested: bool,
}

struct UiState {
    quit_requested: AtomicBool,
    minimize_to_tray: AtomicBool,
    sender: Sender<CommandEvent>,
}

/// Открывает окно и крутит event loop до выхода.
pub fn run(
    sender: Sender<CommandEvent>,
    config: Config,
    locale: Locale,
    start_hidden: bool,
) -> Result<UiExit, slint::PlatformError> {
    let app = App::new()?;
    let state = Arc::new(UiState {
        quit_requested: AtomicBool::new(false),
        minimize_to_tray: AtomicBool::new(config.minimize_to_tray),
        sender: sender.clone(),
    });

    dispatch::install(&app, config.clone(), locale, sender);
    ui::bootstrap(&app, &config, locale, dispatch::discord_connected());

    let close_app = app.clone_strong();
    let close_state = Arc::clone(&state);
    app.on_close_window(move || close_window(&close_app, &close_state));

    // Системное закрытие (Alt+F4, кнопка в панели задач): без этого обработчика
    // Slint закрывает окно сам, минуя `close-window`.
    let request_state = Arc::clone(&state);
    app.window().on_close_requested(move || {
        mark_closed(&request_state);
        slint::CloseRequestResponse::HideWindow
    });

    // `quit-requested` — публичный вызов для трея и внешних интеграций:
    // обработчик висит на флаге, который проверяет таймер трея.
    let quit_state = Arc::clone(&state);
    app.on_quit_requested(move || {
        quit_state.quit_requested.store(true, Ordering::Relaxed);
        quit_state.sender.send(CommandEvent::Shutdown).ok();
    });

    let min_app = app.clone_strong();
    app.on_minimize_window(move || {
        min_app.window().set_minimized(true);
    });
    connect_callbacks(&app, &state);

    let tray = Tray::create().map(Arc::new);
    if start_hidden && config.minimize_to_tray {
        info!(stage = "ui.started_hidden");
    } else {
        app.show()?;
    }

    let ticker = start_ticker(&app);
    let tray_timer = start_tray_timer(&app, &state, tray.clone());
    // `run()` завершается вместе с последним окном, а при работе в трее окно
    // скрыто, поэтому крутим цикл до явного `quit_event_loop` из меню трея.
    let result = slint::run_event_loop_until_quit();
    ticker.stop();
    tray_timer.stop();
    drop(tray);
    state.sender.send(CommandEvent::Shutdown).ok();
    info!(stage = "ui.closed");
    result?;
    Ok(UiExit {
        quit_requested: state.quit_requested.load(Ordering::Relaxed),
    })
}

fn close_window(app: &App, state: &UiState) {
    mark_closed(state);
    app.hide().ok();
}

/// Реакция на закрытие: прячем в трей или просим ядро о выходе.
fn mark_closed(state: &UiState) {
    if state.quit_requested.load(Ordering::Relaxed) {
        return;
    }
    if state.minimize_to_tray.load(Ordering::Relaxed) {
        state.sender.send(CommandEvent::Visible(false)).ok();
        info!(stage = "window.hidden_to_tray");
        return;
    }
    // Без трея: выходим через обработчик таймера.
    state.quit_requested.store(true, Ordering::Relaxed);
    state.sender.send(CommandEvent::Shutdown).ok();
}

fn show_window(app: &App, state: &UiState) {
    app.window().set_minimized(false);
    app.show().ok();
    state.sender.send(CommandEvent::Visible(true)).ok();
    info!(stage = "window.shown");
}

fn connect_callbacks(app: &App, state: &Arc<UiState>) {
    let sender = state.sender.clone();
    app.on_toggle_platform(move |key, enabled| {
        sender
            .send(CommandEvent::Platform {
                key: key.to_string(),
                enabled,
            })
            .ok();
    });

    let sender = state.sender.clone();
    app.on_set_preference(move |key| {
        sender
            .send(CommandEvent::Preference { key: key.to_string() })
            .ok();
    });

    let sender = state.sender.clone();
    app.on_set_language(move |code| {
        sender.send(CommandEvent::Language(code.to_string())).ok();
    });

    let sender = state.sender.clone();
    app.on_hide_activity(move |scope| {
        sender
            .send(CommandEvent::HideActivity {
                scope: scope.to_string(),
            })
            .ok();
    });

    let sender = state.sender.clone();
    app.on_add_domain(move |value| {
        sender.send(CommandEvent::AddDomain(value.to_string())).ok();
    });

    let sender = state.sender.clone();
    app.on_remove_domain(move |value| {
        sender.send(CommandEvent::RemoveDomain(value.to_string())).ok();
    });

    let sender = state.sender.clone();
    app.on_open_url(move |url| {
        let value = url.to_string();
        if crate::model::is_http_url(&value) {
            sender.send(CommandEvent::OpenUrl(value)).ok();
        } else {
            warn!(stage = "ui.open_url_rejected");
        }
    });

    let sender = state.sender.clone();
    app.on_check_updates(move || {
        sender.send(CommandEvent::CheckUpdates).ok();
    });

    let sender = state.sender.clone();
    app.on_apply_update(move || {
        sender.send(CommandEvent::ApplyUpdate).ok();
    });

    app.on_close_update_modal(|| {
        dispatch::deliver(ui::Event::update(ui::UpdateStatus::Idle));
    });
}

fn start_ticker(app: &App) -> Timer {
    let weak = app.as_weak();
    let timer = Timer::default();
    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(TICK_INTERVAL_MS),
        move || {
            if let Some(app) = weak.upgrade()
                && app.window().is_visible()
                && app.get_has_track()
                && !app.get_track_paused()
                && app.get_duration_ms() > 0
            {
                let duration = app.get_duration_ms() as u64;
                let next = (app.get_progress_ms() as u64 + TICK_INTERVAL_MS).min(duration);
                app.set_progress_ms(next as i32);
                app.set_progress_label(ui::format_time(next).into());
            }
        },
    );
    timer
}

fn start_tray_timer(app: &App, state: &Arc<UiState>, tray: Option<Arc<Tray>>) -> Timer {
    let weak = app.as_weak();
    let state = Arc::clone(state);
    let mut throttle = tray::ClickThrottle::new();
    let timer = Timer::default();
    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(TRAY_POLL_MS),
        move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if crate::single_instance::take_show_request() {
                show_window(&app, &state);
            }
            for action in tray::drain(tray.as_deref()) {
                match action {
                    TrayAction::Show => {
                        if throttle.allow(Instant::now()) {
                            show_window(&app, &state);
                        }
                    }
                    TrayAction::Hide => {
                        let _ = app.hide();
                    }
                    TrayAction::Quit => {
                        state.quit_requested.store(true, Ordering::Relaxed);
                        state.sender.send(CommandEvent::Shutdown).ok();
                    }
                }
            }
            if state.quit_requested.load(Ordering::Relaxed) {
                // Останавливаем цикл на следующем витке таймера, уже вне обработчика событий окна.
                let _ = slint::quit_event_loop();
            }
        },
    );
    timer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_interval_matches_legacy_poller() {
        assert_eq!(TICK_INTERVAL_MS, 250);
        assert_eq!(TRAY_POLL_MS, 100);
    }

    #[test]
    fn exit_reports_quit_flag() {
        let exit = UiExit { quit_requested: true };
        assert!(exit.quit_requested);
    }
}
