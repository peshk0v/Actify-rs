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

use std::rc::Rc;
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
/// Интервал таймера настройки окна (иконка/скругление).
const CHROME_POLL_MS: u64 = 50;
/// Первые 2 секунды таймер настройки окна срабатывает на каждом тике.
const CHROME_FAST_TICKS: u32 = 200 / CHROME_POLL_MS as u32;
/// Дальше — раз в секунду (20 × 50 мс).
const CHROME_SLOW_EVERY: u32 = 1000 / CHROME_POLL_MS as u32;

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
    // AppUserModelID — до создания окон: панель задач группирует окно, трей и
    // ярлык как одно приложение.
    prepare_process();
    let app = App::new()?;
    let state = Arc::new(UiState {
        quit_requested: AtomicBool::new(false),
        minimize_to_tray: AtomicBool::new(config.minimize_to_tray),
        sender: sender.clone(),
    });

    dispatch::install(&app, config.clone(), locale, sender);
    ui::bootstrap(&app, &config, locale, dispatch::discord_state());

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
        // HWND появляется внутри event loop; повторная настройка после показа
        // возвращает окну стиль без рамки, если winit успел его пересобрать.
        Timer::single_shot(Duration::from_millis(120), || {
            configure_window();
        });
    }

    let ticker = start_ticker(&app);
    let tray_timer = start_tray_timer(&app, &state, tray.clone());
    // HWND появляется только внутри event loop, поэтому иконка и скругление
    // применяются из таймера, который опрашивает окно до первого успеха.
    let window_chrome = start_window_chrome_timer();
    // `run()` завершается вместе с последним окном, а при работе в трее окно
    // скрыто, поэтому крутим цикл до явного `quit_event_loop` из меню трея.
    let result = slint::run_event_loop_until_quit();
    ticker.stop();
    tray_timer.stop();
    window_chrome.stop();
    drop(tray);
    state.sender.send(CommandEvent::Shutdown).ok();
    info!(stage = "ui.closed");
    result?;
    Ok(UiExit {
        quit_requested: state.quit_requested.load(Ordering::Relaxed),
    })
}

/// До создания окон: явный AppUserModelID процесса.
#[cfg(windows)]
fn prepare_process() {
    if let Err(error) = crate::windows::win32::set_app_user_model_id() {
        warn!(stage = "win32.app_id_failed", error = %error);
    }
}

#[cfg(not(windows))]
fn prepare_process() {}

/// После создания окна: иконка из ресурса exe и скругление углов.
///
/// Нативное окно Slint создаётся уже внутри event loop, поэтому первый вызов
/// возвращает `false`; вызывающий повторяет его из таймера.
#[cfg(windows)]
fn configure_window() -> bool {
    crate::windows::win32::configure_window()
}

#[cfg(not(windows))]
fn configure_window() -> bool {
    false
}

/// Таймер настройки окна: опрашивает окно, пока Slint не создаст `HWND`.
///
/// Первые 2 секунды — каждые 50 мс (окно появляется почти сразу), дальше раз в
/// секунду. Таймер не останавливается после первого успеха: winit возвращает
/// `WS_CAPTION` при показе окна из трея (`set_visible` пересобирает стили), и
/// без повторного применения во время перетаскивания снова появляется
/// классический заголовок. `configure_window` идемпотентен и дешёв: при
/// неизменных стилях это один `FindWindowW` в секунду.
fn start_window_chrome_timer() -> Rc<Timer> {
    let timer = Rc::new(Timer::default());
    let mut ticks: u32 = 0;
    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(CHROME_POLL_MS),
        move || {
            ticks = ticks.saturating_add(1);
            if ticks > CHROME_FAST_TICKS && !ticks.is_multiple_of(CHROME_SLOW_EVERY) {
                return;
            }
            configure_window();
        },
    );
    timer
}

#[cfg(windows)]
fn window_drag_begin() {
    crate::windows::win32::begin_window_drag();
}

#[cfg(not(windows))]
fn window_drag_begin() {}

#[cfg(windows)]
fn window_drag_move() {
    crate::windows::win32::move_window();
}

#[cfg(not(windows))]
fn window_drag_move() {}

#[cfg(windows)]
fn window_drag_end() {
    crate::windows::win32::end_window_drag();
}

#[cfg(not(windows))]
fn window_drag_end() {}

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
    // `set_visible` в winit пересобирает стили окна (`WS_CAPTION` возвращается),
    // поэтому сразу и с задержкой снова снимаем рамку.
    configure_window();
    Timer::single_shot(Duration::from_millis(120), || {
        configure_window();
    });
    state.sender.send(CommandEvent::Visible(true)).ok();
    info!(stage = "window.shown");
}

fn connect_callbacks(app: &App, state: &Arc<UiState>) {
    app.on_begin_window_drag(window_drag_begin);
    app.on_move_window(window_drag_move);
    app.on_end_window_drag(window_drag_end);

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

/// Позиция для тикера: считается от снимка `captured_at`, а не инкрементом.
///
/// Нужна, чтобы прогресс не «замирал» при скрытом окне и не убегал, когда
/// снимок приходит раз в несколько секунд. `None` — прогресс показывать нельзя
/// (нет трека, live-трансляция или неизвестная длительность).
pub fn tick_progress(view: &ui::NowPlayingView, now: Instant) -> Option<u64> {
    if !view.has_track || view.duration_ms == 0 || view.is_live() {
        return None;
    }
    Some(view.progress_at(now))
}

fn start_ticker(app: &App) -> Timer {
    let weak = app.as_weak();
    let timer = Timer::default();
    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(TICK_INTERVAL_MS),
        move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            // Скрытое окно не мешает расчёту: это арифметика без обращения к UI.
            let Some(view) = dispatch::current_track() else {
                return;
            };
            let Some(position) = tick_progress(&view, Instant::now()) else {
                return;
            };
            let label = ui::format_time(position);
            // Обновляем окно только когда сменилась целая секунда.
            if app.get_progress_label().as_str() == label {
                return;
            }
            app.set_progress_ms(position.min(i32::MAX as u64) as i32);
            app.set_progress_label(label.into());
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
    use crate::platform::Platform;

    fn view(platform: Platform, duration_ms: u64, paused: bool, captured_at: Instant) -> ui::NowPlayingView {
        ui::NowPlayingView {
            has_track: true,
            platform,
            duration_ms,
            position_ms: 30_000,
            paused,
            captured_at,
            ..ui::NowPlayingView::default()
        }
    }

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

    #[test]
    fn tick_progress_is_derived_from_capture_time() {
        let captured = Instant::now();
        let playing = view(Platform::Spotify, 200_000, false, captured);
        assert_eq!(tick_progress(&playing, captured), Some(30_000));
        assert_eq!(
            tick_progress(&playing, captured + Duration::from_secs(2)),
            Some(32_000)
        );

        // Пауза не двигает позицию, но она всё равно берётся из снимка.
        let paused = view(Platform::Spotify, 200_000, true, captured);
        assert_eq!(
            tick_progress(&paused, captured + Duration::from_secs(5)),
            Some(30_000)
        );

        // Live и неизвестная длительность прогресс не показывают.
        let stream = view(Platform::Twitch, 0, false, captured);
        assert_eq!(tick_progress(&stream, captured), None);
        let unknown = view(Platform::YouTube, 0, false, captured);
        assert_eq!(tick_progress(&unknown, captured), None);

        // Нет трека — тикеру нечего обновлять.
        let empty = ui::NowPlayingView {
            duration_ms: 200_000,
            ..ui::NowPlayingView::default()
        };
        assert_eq!(tick_progress(&empty, captured), None);
    }
}
