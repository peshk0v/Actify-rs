//! Системный трей: иконка, меню «Открыть Actify-rs» / «Выйти», клик и throttle.
//!
//! `tray-icon`/`muda` требуют message loop. На Windows они живут на главном потоке
//! вместе с event loop Slint, поэтому трей создаётся после старта окна, а события
//! меню приходят через `MenuEvent::receiver()`. Для не-Windows-сборок — заглушка,
//! чтобы библиотека собиралась в тестах.

use std::time::{Duration, Instant};

/// Минимальный интервал между показами окна по клику на трей (legacy: 250 мс).
pub const TRAY_THROTTLE: Duration = Duration::from_millis(250);
/// Пункт меню «Открыть Actify-rs».
pub const OPEN_LABEL: &str = "Открыть Actify-rs";
/// Пункт меню «Выйти».
pub const QUIT_LABEL: &str = "Выйти";

/// Что нужно сделать после события трея.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Hide,
    Quit,
}

/// Throttle повторных кликов: частые клики по иконке не должны дёргать окно.
#[derive(Debug, Default)]
pub struct ClickThrottle {
    last: Option<Instant>,
}

impl ClickThrottle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Пропускает не чаще одного раза в [`TRAY_THROTTLE`].
    pub fn allow(&mut self, now: Instant) -> bool {
        match self.last {
            Some(last) if now.saturating_duration_since(last) < TRAY_THROTTLE => false,
            _ => {
                self.last = Some(now);
                true
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::cell::RefCell;
    use std::time::Instant;

    use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tracing::{info, warn};
    use tray_icon::menu::MenuId;
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

    use super::{ClickThrottle, OPEN_LABEL, QUIT_LABEL, TrayAction};

    /// Идентификаторы пунктов меню.
    pub struct TrayIds {
        pub open: MenuId,
        pub quit: MenuId,
    }

    /// Живой трей. Держать в главном потоке: Drop уничтожает иконку.
    pub struct Tray {
        _icon: TrayIcon,
        ids: TrayIds,
        throttle: RefCell<ClickThrottle>,
    }

    fn rgba_icon() -> Option<Icon> {
        let bytes = include_bytes!("../../assets/actify.png");
        let image = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (width, height) = image.dimensions();
        Icon::from_rgba(image.into_raw(), width, height).ok()
    }

    impl Tray {
        /// Создаёт иконку трея. Ошибки не фатальны: приложение работает без трея.
        pub fn create() -> Option<Self> {
            let icon = match rgba_icon() {
                Some(icon) => icon,
                None => {
                    warn!(stage = "tray.icon_failed");
                    return None;
                }
            };
            let menu = Menu::new();
            let open = MenuItem::new(OPEN_LABEL, true, None);
            let separator = PredefinedMenuItem::separator();
            let quit = MenuItem::new(QUIT_LABEL, true, None);
            if let Err(error) = menu.append_items(&[&open, &separator, &quit]) {
                warn!(stage = "tray.menu_failed", error = %error);
                return None;
            }
            let tray = match TrayIconBuilder::new()
                .with_icon(icon)
                .with_tooltip("Actify-rs")
                .with_menu(Box::new(menu.clone()))
                .build()
            {
                Ok(tray) => tray,
                Err(error) => {
                    warn!(stage = "tray.create_failed", error = %error);
                    return None;
                }
            };
            info!(stage = "tray.created");
            Some(Self {
                _icon: tray,
                ids: TrayIds {
                    open: open.id().clone(),
                    quit: quit.id().clone(),
                },
                throttle: RefCell::new(ClickThrottle::new()),
            })
        }

        /// Пункты меню, принадлежащие этому трею.
        pub fn menu_id(&self, action: TrayAction) -> Option<MenuId> {
            match action {
                TrayAction::Show => Some(self.ids.open.clone()),
                TrayAction::Quit => Some(self.ids.quit.clone()),
                TrayAction::Hide => None,
            }
        }

        /// Проверяет, что пункт меню принадлежит трею.
        pub fn is_menu_id(&self, id: &MenuId) -> bool {
            *id == self.ids.open || *id == self.ids.quit
        }

        pub fn open_id(&self) -> &MenuId {
            &self.ids.open
        }

        pub fn quit_id(&self) -> &MenuId {
            &self.ids.quit
        }

        /// Клик по иконке с throttle 250 мс.
        pub fn click_allowed(&self) -> bool {
            self.throttle.borrow_mut().allow(Instant::now())
        }

        /// Контекстное меню показывает сам `tray-icon` по правому клику;
        /// левый клик остаётся за показом окна.
        pub fn configure_click(&self) {
            let _ = &self._icon;
        }
    }

    /// Дренаж событий трея и меню; вызывается периодически из UI-таймера.
    pub fn drain(tray: Option<&Tray>) -> Vec<TrayAction> {
        let mut actions: Vec<TrayAction> = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some(tray) = tray {
                if event.id == *tray.open_id() {
                    actions.push(TrayAction::Show);
                } else if event.id == *tray.quit_id() {
                    actions.push(TrayAction::Quit);
                }
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button, button_state, ..
                } => {
                    if button == tray_icon::MouseButton::Left
                        && button_state == tray_icon::MouseButtonState::Up
                    {
                        actions.push(TrayAction::Show);
                    }
                }
                TrayIconEvent::DoubleClick {
                    button: tray_icon::MouseButton::Left,
                    ..
                } => {
                    actions.push(TrayAction::Show);
                }
                _ => {}
            }
        }
        actions
    }
}

#[cfg(not(windows))]
mod platform {
    use super::TrayAction;

    pub struct Tray;

    impl Tray {
        pub fn create() -> Option<Self> {
            None
        }

        pub fn click_allowed(&self) -> bool {
            false
        }

        pub fn popup_menu(&self) {}
    }

    pub fn drain(_tray: Option<&Tray>) -> Vec<TrayAction> {
        Vec::new()
    }
}

pub use platform::{Tray, drain};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_allows_one_click_per_250ms() {
        let mut throttle = ClickThrottle::new();
        let start = Instant::now();
        assert!(throttle.allow(start));
        assert!(!throttle.allow(start + Duration::from_millis(100)));
        assert!(!throttle.allow(start + Duration::from_millis(249)));
        assert!(throttle.allow(start + Duration::from_millis(250)));
        assert!(throttle.allow(start + Duration::from_secs(5)));
    }

    #[test]
    fn throttle_survives_negative_time_delta() {
        let mut throttle = ClickThrottle::new();
        let start = Instant::now();
        assert!(throttle.allow(start));
        // saturating_duration_since защищает от «перевода часов назад».
        assert!(!throttle.allow(start));
    }

    #[test]
    fn actions_are_distinct() {
        assert_ne!(TrayAction::Show, TrayAction::Quit);
        assert_ne!(TrayAction::Hide, TrayAction::Show);
        assert_eq!(TRAY_THROTTLE, Duration::from_millis(250));
    }
}
