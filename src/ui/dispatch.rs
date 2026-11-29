//! Диспетчер событий: всё общение с окном Slint идёт через поток event loop.

use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};

use slint::{ComponentHandle, SharedString};

use crate::config::Config;
use crate::ui::command::CommandEvent;
use crate::ui::strings::Locale;
use crate::ui::{self, App, Event, Platform, UpdateStatus};

struct Inner {
    app: App,
    config: Mutex<Config>,
    locale: Mutex<Locale>,
    current: Mutex<Option<ui::NowPlayingView>>,
    discord: Mutex<ui::DiscordState>,
    toast_seq: Mutex<u64>,
}

thread_local! {
    static UI: OnceLock<Rc<Inner>> = const { OnceLock::new() };
}

// Канал «UI → ядро»; хранится только в потоке event loop.
thread_local! {
    static SENDER: std::cell::RefCell<Option<Sender<CommandEvent>>> = const { std::cell::RefCell::new(None) };
}

fn inner() -> Option<Rc<Inner>> {
    UI.with(|slot| slot.get().cloned())
}

pub fn install(app: &App, config: Config, locale: Locale, sender: Sender<CommandEvent>) {
    let inner = Rc::new(Inner {
        app: app.clone_strong(),
        config: Mutex::new(config),
        locale: Mutex::new(locale),
        current: Mutex::new(None),
        discord: Mutex::new(ui::DiscordState::default()),
        toast_seq: Mutex::new(0),
    });
    UI.with(|slot| {
        let _ = slot.set(inner);
    });
    SENDER.with(|cell| {
        *cell.borrow_mut() = Some(sender);
    });
}

pub fn app() -> Option<App> {
    inner().map(|inner| inner.app.clone_strong())
}

/// Отправляет команду в ядро. Вызывается из коллбеков окна, поэтому не блокирует.
pub fn send(command: CommandEvent) {
    SENDER.with(|cell| {
        if let Some(sender) = cell.borrow().as_ref()
            && sender.send(command).is_err()
        {
            tracing::debug!(stage = "ui.command_channel_closed");
        }
    });
}

pub fn config() -> Config {
    inner()
        .and_then(|inner| inner.config.lock().ok().map(|guard| guard.clone()))
        .unwrap_or_default()
}

pub fn set_config(next: Config) {
    if let Some(inner) = inner()
        && let Ok(mut guard) = inner.config.lock()
    {
        *guard = next;
    }
}

pub fn locale() -> Locale {
    inner()
        .and_then(|inner| inner.locale.lock().ok().map(|guard| *guard))
        .unwrap_or(Locale::Ru)
}

pub fn set_locale(locale: Locale) {
    if let Some(inner) = inner()
        && let Ok(mut guard) = inner.locale.lock()
    {
        *guard = locale;
    }
}

pub fn current_track() -> Option<ui::NowPlayingView> {
    inner().and_then(|inner| inner.current.lock().ok().and_then(|guard| guard.clone()))
}

pub fn current_platform() -> Option<Platform> {
    current_track().map(|view| view.platform)
}

pub fn discord_state() -> ui::DiscordState {
    inner()
        .and_then(|inner| inner.discord.lock().ok().map(|guard| *guard))
        .unwrap_or_default()
}

fn push_on_loop(work: impl FnOnce() + Send + 'static) {
    if slint::invoke_from_event_loop(work).is_err() {
        tracing::warn!(stage = "ui.event_loop_unavailable");
    }
}

/// Применяет событие в потоке event loop (вызывать через `invoke_from_event_loop`).
pub fn deliver(event: Event) {
    push_on_loop(move || apply(event));
}

/// То же, что [`deliver`], но вычисляет событие уже в потоке окна:
/// обложку и статусы читают только там, где живут объекты Slint.
pub fn deliver_with(produce: impl FnOnce() -> Event + Send + 'static) {
    push_on_loop(move || apply(produce()));
}

fn apply(event: Event) {
    let Some(inner) = inner() else {
        return;
    };
    let app = &inner.app;
    let locale = inner.locale.lock().map(|guard| *guard).unwrap_or(Locale::Ru);
    match event {
        Event::NowPlaying(view) => {
            let previous_art = inner
                .current
                .lock()
                .ok()
                .and_then(|guard| guard.as_ref().and_then(|item| item.artwork_url.clone()));
            ui::apply_now_playing(app, &view, locale);
            let config = inner.config.lock().map(|guard| guard.clone()).unwrap_or_default();
            ui::apply_platforms(app, &config, Some(&view), locale);
            if previous_art != view.artwork_url {
                ui::apply_artwork(app, view.artwork_url.as_deref());
            }
            if let Ok(mut guard) = inner.current.lock() {
                *guard = Some(*view);
            }
        }
        Event::Discord(state) => {
            if let Ok(mut guard) = inner.discord.lock() {
                *guard = state;
            }
            ui::apply_discord(app, state, locale);
        }
        Event::ConfigChanged(next) => {
            if let Ok(mut guard) = inner.config.lock() {
                *guard = (*next).clone();
            }
            ui::apply_config(app, &next, locale);
            let current = inner.current.lock().ok().and_then(|guard| guard.clone());
            ui::apply_platforms(app, &next, current.as_ref(), locale);
            let discord = inner.discord.lock().map(|guard| *guard).unwrap_or_default();
            ui::apply_discord(app, discord, locale);
        }
        Event::Toast(message) => show_toast(&inner, message),
        Event::UpdateState(status) => ui::apply_update_state(app, &status),
    }
}

/// Показывает тост на 2.6 с; повторный вызов заменяет текст и продлевает показ.
fn show_toast(inner: &Inner, message: String) {
    let sequence = {
        let mut guard = inner
            .toast_seq
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *guard = guard.wrapping_add(1);
        *guard
    };
    inner.app.set_toast_text(SharedString::from(message));
    inner.app.set_toast_visible(true);
    let weak = inner.app.as_weak();
    let counter = std::sync::Arc::new(Counter::default());
    counter.set(sequence);
    push_on_loop(move || hide_after(weak, sequence, counter));
}

#[derive(Default)]
struct Counter {
    value: Mutex<u64>,
}

impl Counter {
    fn set(&self, value: u64) {
        if let Ok(mut guard) = self.value.lock() {
            *guard = value;
        }
    }
}

fn hide_after(weak: slint::Weak<App>, sequence: u64, counter: Arc<Counter>) {
    static RUNTIME: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    let runtime = RUNTIME.get_or_init(crate::http::current_thread_runtime);
    let Some(runtime) = runtime else {
        return;
    };
    runtime.spawn(async move {
        tokio::time::sleep(ui::TOAST_DURATION).await;
        let latest = counter.value.lock().map(|guard| *guard).unwrap_or_default();
        if latest != sequence {
            return;
        }
        push_on_loop(move || {
            if let Some(app) = weak.upgrade() {
                app.set_toast_visible(false);
            }
        });
    });
}

/// Стабильный ярлык статуса обновлений (используется в тестах и логах).
pub fn update_status_label(status: &UpdateStatus) -> &'static str {
    match status {
        UpdateStatus::Idle => "idle",
        UpdateStatus::Checking => "checking",
        UpdateStatus::Available { .. } => "available",
        UpdateStatus::Installing => "installing",
        UpdateStatus::UpToDate => "up-to-date",
        UpdateStatus::Unavailable => "unavailable",
    }
}

/// Тост, который сейчас виден (для тестов и логов).
pub fn toast_text() -> String {
    inner()
        .map(|inner| inner.app.get_toast_text().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn accessors_before_install_are_safe() {
        assert!(current_track().is_none());
        assert!(!discord_state().available);
        assert_eq!(locale(), Locale::Ru);
        assert!(config().show_listen_button);
        assert!(toast_text().is_empty());
        send(CommandEvent::Shutdown);
        deliver(Event::Discord(ui::DiscordState {
            available: true,
            publishing: false,
        }));
    }

    #[test]
    fn update_status_labels_are_stable() {
        assert_eq!(update_status_label(&UpdateStatus::Idle), "idle");
        assert_eq!(update_status_label(&UpdateStatus::Checking), "checking");
        assert_eq!(update_status_label(&UpdateStatus::Unavailable), "unavailable");
        assert_eq!(
            update_status_label(&UpdateStatus::Available {
                latest: "1.0.0".to_string(),
                notes: String::new()
            }),
            "available"
        );
        assert_eq!(update_status_label(&UpdateStatus::UpToDate), "up-to-date");
        assert_eq!(update_status_label(&UpdateStatus::Installing), "installing");
    }

    #[test]
    fn now_playing_view_captures_platform() {
        let view = ui::NowPlayingView {
            has_track: true,
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: String::new(),
            platform: Platform::YouTube,
            paused: false,
            site: None,
            url: None,
            artwork_url: None,
            duration_ms: 1000,
            position_ms: 0,
            captured_at: Instant::now(),
        };
        assert_eq!(view.platform, Platform::YouTube);
        assert_eq!(current_platform(), None);
    }
}
