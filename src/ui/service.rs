//! Send-фасад для рабочего потока: окно Slint живёт только в event loop.
//!
//! Ядро не держит `App` напрямую — оно шлёт [`CommandEvent`] в канал и события
//! в диспетчер, который исполняет их через `invoke_from_event_loop`.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::config::Config;
use crate::ui::NowPlayingView;
use crate::ui::command::CommandEvent;
use crate::ui::dispatch;
use crate::ui::strings::Locale;
use crate::ui::{Event, dispatch as events};

/// Канал «UI → ядро», публикация событий и общий снимок конфигурации.
pub struct UiService {
    sender: Sender<CommandEvent>,
    config: Arc<Mutex<Config>>,
    locale: Arc<Mutex<Locale>>,
    config_path: PathBuf,
}

impl UiService {
    pub fn new(sender: Sender<CommandEvent>, config: Config, locale: Locale, config_path: PathBuf) -> Self {
        Self {
            sender,
            config: Arc::new(Mutex::new(config)),
            locale: Arc::new(Mutex::new(locale)),
            config_path,
        }
    }

    pub fn send(&self, event: CommandEvent) {
        if self.sender.send(event).is_err() {
            tracing::debug!(stage = "ui.command_channel_closed");
        }
    }

    /// Отправляет событие в окно (если оно ещё живо).
    pub fn publish(&self, event: Event) {
        events::deliver(event);
    }

    pub fn config(&self) -> Config {
        self.config.lock().map(|guard| guard.clone()).unwrap_or_default()
    }

    pub fn replace_config(&self, config: Config) {
        if let Ok(mut guard) = self.config.lock() {
            *guard = config;
        }
    }

    pub fn config_path(&self) -> PathBuf {
        self.config_path.clone()
    }

    pub fn locale(&self) -> Locale {
        self.locale.lock().map(|guard| *guard).unwrap_or(Locale::Ru)
    }

    pub fn set_locale(&self, locale: Locale) {
        if let Ok(mut guard) = self.locale.lock() {
            *guard = locale;
        }
    }

    /// Текущий трек; читается в потоке окна, иначе — `None`.
    pub fn current_track(&self) -> Option<NowPlayingView> {
        dispatch::current_track()
    }

    pub fn toast(&self, message: impl Into<String>) {
        self.publish(Event::Toast(message.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_keeps_config_and_locale() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let service = UiService::new(
            sender,
            Config::default(),
            Locale::En,
            PathBuf::from("config.json"),
        );
        assert_eq!(service.locale(), Locale::En);
        assert!(service.config().show_listen_button);
        service.send(CommandEvent::Shutdown);
        assert!(matches!(receiver.recv(), Ok(CommandEvent::Shutdown)));
        assert_eq!(service.config_path(), PathBuf::from("config.json"));
    }

    #[test]
    fn config_replacement_is_visible_to_readers() {
        let (sender, _receiver) = std::sync::mpsc::channel();
        let service = UiService::new(sender, Config::default(), Locale::Ru, PathBuf::from("c.json"));
        let next = Config {
            show_paused_track: true,
            ..Config::default()
        };
        service.replace_config(next);
        assert!(service.config().show_paused_track);
    }
}
