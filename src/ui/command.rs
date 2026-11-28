//! Команды UI → ядро и общий тип событий ядро → UI.

use crate::config::Config;
use crate::ui::{Event, NowPlayingView, UpdateStatus};

/// То, что окно отправляет в рабочий поток по mpsc-каналу.
#[derive(Debug, Clone)]
pub enum CommandEvent {
    Platform {
        key: String,
        enabled: bool,
    },
    /// Клик по переключателю: ядро инвертирует текущее значение.
    Preference {
        key: String,
    },
    Language(String),
    HideActivity {
        scope: String,
    },
    AddDomain(String),
    RemoveDomain(String),
    OpenUrl(String),
    CheckUpdates,
    ApplyUpdate,
    Minimize,
    /// Окно скрыли/показали: прогресс-тикеру это важно.
    Visible(bool),
    Shutdown,
}

impl Event {
    pub fn now_playing(view: NowPlayingView) -> Self {
        Self::NowPlaying(Box::new(view))
    }

    pub fn config(config: Config) -> Self {
        Self::ConfigChanged(Box::new(config))
    }

    pub fn update(status: UpdateStatus) -> Self {
        Self::UpdateState(Box::new(status))
    }
}
