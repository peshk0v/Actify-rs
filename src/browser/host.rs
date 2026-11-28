//! Сбор браузерного мира: окна, адресные строки, вкладки, фокус.
//!
//! Legacy bridge собирает эти данные на каждом опросе (350 мс) и передаёт их в
//! скоринг медиа-сессий. Здесь тот же снимок, но без CDP: CDP — асинхронный и
//! подключается отдельно (`browser::cdp`).

use crate::browser::BrowserWindow;
use crate::browser::uia;
use crate::windows::window::{self, WindowInfo};

/// Снимок браузерного окружения на один тик.
#[derive(Debug, Clone, Default)]
pub struct BrowserWorld {
    pub visible: Vec<WindowInfo>,
    pub browsers: Vec<BrowserWindow>,
    pub foreground_title: String,
    pub foreground_handle: i64,
    pub foreground_is_browser: bool,
    pub last_browser_handle: i64,
}

impl BrowserWorld {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Собирает окна и читает UIA-контекст каждого браузерного окна.
    ///
    /// `previous_browser_handle` — последнее браузерное окно в фокусе: если
    /// сейчас в фокусе не браузер, оно сохраняется (иначе первый опрос после
    /// запуска Actify потерял бы выбор пользователя).
    pub fn collect(previous_browser_handle: i64) -> Self {
        let visible = window::visible_windows();
        let mut browsers = Vec::new();
        for info in window::browser_windows(&visible) {
            let (url, tabs) = uia::read_window(info.handle);
            browsers.push(BrowserWindow {
                handle: info.handle,
                title: info.title,
                url: url.unwrap_or_default(),
                tabs,
            });
        }
        let foreground = window::describe(window::foreground_handle());
        let foreground_handle = foreground.as_ref().map(|item| item.handle).unwrap_or(0);
        let foreground_is_browser = foreground.as_ref().is_some_and(window::is_browser_window);
        let foreground_title = foreground
            .as_ref()
            .map(|item| item.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(window::foreground_title);
        let last_browser_handle = resolve_last_browser_handle(
            foreground_is_browser,
            foreground_handle,
            previous_browser_handle,
            &visible,
        );
        Self {
            visible,
            browsers,
            foreground_title,
            foreground_handle,
            foreground_is_browser,
            last_browser_handle,
        }
    }

    pub fn windows_with(&self) -> Vec<BrowserWindow> {
        self.browsers.clone()
    }
}

/// Выбор «последнего браузерного окна»: фокус браузера важнее сохранённого
/// значения, сохранённое значение важнее самого верхнего окна.
pub fn resolve_last_browser_handle(
    foreground_is_browser: bool,
    foreground_handle: i64,
    previous_browser_handle: i64,
    visible: &[WindowInfo],
) -> i64 {
    if foreground_is_browser && foreground_handle != 0 {
        return foreground_handle;
    }
    if previous_browser_handle != 0 {
        return previous_browser_handle;
    }
    window::most_recent_browser(visible).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(handle: i64, process: &str, class_name: &str, title: &str, foreground: bool) -> WindowInfo {
        WindowInfo {
            handle,
            title: title.to_string(),
            class_name: class_name.to_string(),
            process: process.to_string(),
            foreground,
        }
    }

    #[test]
    fn focused_browser_becomes_the_last_browser() {
        let visible = vec![window(1, "chrome", "Chrome_WidgetWin_1", "A", false)];
        assert_eq!(resolve_last_browser_handle(true, 7, 3, &visible), 7);
    }

    #[test]
    fn previous_browser_survives_focus_on_another_app() {
        let visible = vec![
            window(1, "chrome", "Chrome_WidgetWin_1", "A", false),
            window(2, "code", "Chrome_WidgetWin_1", "B", true),
        ];
        assert_eq!(resolve_last_browser_handle(false, 2, 1, &visible), 1);
    }

    #[test]
    fn first_poll_falls_back_to_topmost_browser() {
        let visible = vec![
            window(1, "explorer", "CabinetWClass", "Folder", true),
            window(2, "msedge", "Chrome_WidgetWin_1", "Tab", false),
        ];
        assert_eq!(resolve_last_browser_handle(false, 1, 0, &visible), 2);
        assert_eq!(resolve_last_browser_handle(false, 0, 0, &[]), 0);
    }

    #[test]
    fn empty_world_is_usable() {
        let world = BrowserWorld::empty();
        assert!(world.browsers.is_empty());
        assert_eq!(world.foreground_handle, 0);
        assert_eq!(world.last_browser_handle, 0);
    }
}
