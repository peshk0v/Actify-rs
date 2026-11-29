//! Win32-настройки нативного окна Slint: AppUserModelID, иконка из ресурса exe,
//! скруглённые углы и прозрачные пиксели за пределами закругления.
//!
//! Slint 1.19 не отдаёт `HWND` через публичный Rust API, поэтому окно своего
//! процесса ищется перечислением окон: `EnumWindows` + `GetWindowThreadProcessId`
//! и класса `"Window Class"` (его регистрирует winit). Нативное окно
//! создаётся только при старте event loop, поэтому настройки применяются
//! повторно из таймера `ui::shell` (см. [`configure_window`]).
//!
//! Иконка окна берётся не из `IDI_APPLICATION`, а из ресурса с номером 1,
//! который `build.rs` встраивает в exe: `LoadImageW(hinstance, MAKEINTRESOURCEW(1))`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

use ::windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use ::windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_NCRENDERING_POLICY, DWMWA_TRANSITIONS_FORCEDISABLED,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use ::windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, HGDIOBJ, SetWindowRgn};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::System::Threading::GetCurrentProcessId;
use ::windows::Win32::UI::HiDpi::GetDpiForWindow;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use ::windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GA_ROOT, GCLP_HICON, GCLP_HICONSM, GW_OWNER, GWL_STYLE, GetAncestor,
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, LoadImageW, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetClassLongPtrW,
    SetWindowLongPtrW, SetWindowPos, WM_SETICON, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME, WS_VISIBLE,
};
use ::windows::core::{BOOL, HSTRING, PCWSTR};
use tracing::{debug, info, warn};

/// Идентификатор иконки в ресурсах exe (`build.rs`: `1 ICON "actify.ico"`).
const ICON_RESOURCE_ID: u32 = 1;
/// Класс окна, который регистрирует winit 0.30.
const WINIT_WINDOW_CLASS: &str = "Window Class";
/// Кадр `.ico` для большой иконки окна (панель задач, Alt+Tab).
const BIG_ICON_SIZE: i32 = 64;
/// Радиус скругления окна из `ui/app.slint` (`Rectangle border-radius: 14px`).
const WINDOW_RADIUS: u32 = 14;
/// Идентификатор приложения для панели задач: окно, трей и ярлык должны
/// группироваться как одно приложение.
pub const APP_USER_MODEL_ID: &str = "peshk0v.ActifyRs";

/// `HWND`, для которого иконка уже применена (0 — ещё нет).
static ICON_HWND: AtomicIsize = AtomicIsize::new(0);
/// `HWND`, для которого стили без рамки уже применены.
static FRAMELESS_HWND: AtomicIsize = AtomicIsize::new(0);
/// Размер окна, для которого уже установлен регион: `width << 32 | height`.
static REGION_SIZE: AtomicU64 = AtomicU64::new(0);
/// Последнее окно переднего плана: смена активации требует сброса DWM-рамки.
static FOREGROUND_HWND: AtomicIsize = AtomicIsize::new(0);

/// Ошибка правки нативного окна. `Display` используется в логах.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Win32Error {
    /// Окно ещё не создано (или уже уничтожено).
    WindowNotFound,
    /// Ресурс иконки (ID 1) недоступен.
    IconResource,
    /// Не удалось установить регион скругления.
    Region,
}

impl std::fmt::Display for Win32Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WindowNotFound => formatter.write_str("window of the current process not found"),
            Self::IconResource => formatter.write_str("icon resource #1 is missing from the exe"),
            Self::Region => formatter.write_str("SetWindowRgn failed"),
        }
    }
}

impl std::error::Error for Win32Error {}

/// `MAKEINTRESOURCEW(1)`: ресурс по номеру, а не по имени.
const fn make_int_resource(id: u32) -> PCWSTR {
    PCWSTR(id as usize as *const u16)
}

/// Кандидат `EnumWindows`: top-level окно своего процесса, без владельца,
/// с классом winit. Видимость не фильтруется: `--hidden` создаёт скрытое окно.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Candidate {
    hwnd: isize,
    visible: bool,
}

struct EnumState {
    process: u32,
    found: Option<Candidate>,
}

/// Имя класса окна: winit-окно узнаётся по `"Window Class"`.
fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let written = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if written <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..written as usize])
}

fn from_handle(handle: isize) -> HWND {
    HWND(handle as *mut c_void)
}

unsafe extern "system" fn enum_window(handle: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` — указатель на живой `EnumState` вызывающего кадра.
    let state = unsafe { &mut *(lparam.0 as *mut EnumState) };
    let mut pid = 0u32;
    // SAFETY: обычный вызов callback-а EnumWindows.
    unsafe {
        GetWindowThreadProcessId(handle, Some(&mut pid));
    }
    if pid != state.process || !class_name(handle).eq_ignore_ascii_case(WINIT_WINDOW_CLASS) {
        return true.into();
    }
    // У окна Slint нет владельца; окна с владельцем — чужие popup-ы.
    if unsafe { GetWindow(handle, GW_OWNER) }.is_ok_and(|owner| !owner.0.is_null()) {
        return true.into();
    }
    let style = unsafe { GetWindowLongPtrW(handle, GWL_STYLE) };
    let candidate = Candidate {
        hwnd: handle.0 as isize,
        visible: style & WS_VISIBLE.0 as isize != 0,
    };
    // Видимое окно важнее скрытого.
    match state.found {
        Some(current) if current.visible || !candidate.visible => {}
        _ => state.found = Some(candidate),
    }
    true.into()
}

/// `HWND` главного окна этого процесса.
pub fn find_window() -> Option<isize> {
    let process = unsafe { GetCurrentProcessId() };
    let class = HSTRING::from(WINIT_WINDOW_CLASS);
    if let Ok(found) = unsafe { FindWindowW(&class, PCWSTR::null()) }
        && !found.0.is_null()
    {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(found, Some(&mut pid));
        }
        if pid == process {
            let root = unsafe { GetAncestor(found, GA_ROOT) };
            return Some(if root.0.is_null() { found } else { root }.0 as isize);
        }
    }

    let mut state = EnumState { process, found: None };
    let pointer = &mut state as *mut EnumState as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_window), LPARAM(pointer));
    }
    state.found.map(|candidate| candidate.hwnd)
}

/// Явный AppUserModelID процесса: панель задач группирует окно, трей и ярлык
/// как одно приложение. Вызывать до создания окон.
pub fn set_app_user_model_id() -> Result<(), Win32Error> {
    let id = HSTRING::from(APP_USER_MODEL_ID);
    unsafe { SetCurrentProcessExplicitAppUserModelID(&id) }.map_err(|_| Win32Error::WindowNotFound)
}

/// Иконка окна из ресурса exe: большая 64 px (панель задач, Alt+Tab) и малая
/// по DPI окна (титул, маленькая иконка в панели задач).
///
/// Кадры из `LoadImageW` кэшируются системой по (hinstance, resource, размер,
/// флаги), поэтому `LR_SHARED` с фиксированным размером — один HICON на всё
/// время работы процесса.
pub fn fix_window_icon() -> Result<(), Win32Error> {
    let hwnd = from_handle(find_window().ok_or(Win32Error::WindowNotFound)?);
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|_| Win32Error::IconResource)?;

    let big = unsafe {
        LoadImageW(
            Some(instance.into()),
            make_int_resource(ICON_RESOURCE_ID),
            IMAGE_ICON,
            BIG_ICON_SIZE,
            BIG_ICON_SIZE,
            LR_SHARED,
        )
    }
    .map_err(|_| Win32Error::IconResource)?;

    let small_size = small_icon_size(unsafe { GetDpiForWindow(hwnd) });
    let small = unsafe {
        LoadImageW(
            Some(instance.into()),
            make_int_resource(ICON_RESOURCE_ID),
            IMAGE_ICON,
            small_size,
            small_size,
            LR_SHARED,
        )
    }
    .map_err(|_| Win32Error::IconResource)?;

    unsafe {
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(big.0 as isize)),
        );
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(small.0 as isize)),
        );
        // Alt+Tab и «переключение задач» берут иконку из класса окна.
        SetClassLongPtrW(hwnd, GCLP_HICON, big.0 as isize);
        SetClassLongPtrW(hwnd, GCLP_HICONSM, small.0 as isize);
    }
    // `LR_SHARED`: иконкой владеет система, освобождать не нужно.
    Ok(())
}

/// Сторона малой иконки для DPI окна: 16 px при 100 %, 20 при 125 %,
/// 24 при 150 %, 32 при 200 %.
fn small_icon_size(dpi: u32) -> i32 {
    if dpi == 0 {
        return 16;
    }
    i32::try_from(dpi.saturating_mul(16).div_ceil(96))
        .unwrap_or(32)
        .clamp(16, 32)
}

/// Радиус скругления в физических пикселях для DPI окна.
fn radius_for_dpi(dpi: u32) -> i32 {
    if dpi == 0 {
        return WINDOW_RADIUS as i32;
    }
    i32::try_from(WINDOW_RADIUS.saturating_mul(dpi).div_ceil(96))
        .unwrap_or(WINDOW_RADIUS as i32)
        .max(2)
}

/// Состояние ручного перетаскивания заголовка.
#[derive(Debug, Clone, Copy)]
struct DragState {
    hwnd: isize,
    offset_x: i32,
    offset_y: i32,
}

static DRAG: std::sync::Mutex<Option<DragState>> = std::sync::Mutex::new(None);

/// Начало перетаскивания окна за заголовок.
///
/// Системный `WindowMoveArea`/`SC_MOVE` не используется: winit держит
/// `WS_CAPTION` в стиле окна, и Windows во время системного перемещения рисует
/// классический заголовок с кнопками поверх кастомного (см. `apply_frameless_style`).
/// Здесь запоминается смещение курсора внутри окна; дальше окно двигается
/// через `SetWindowPos` на каждом `moved` из Slint.
pub fn begin_window_drag() {
    let Some(hwnd) = find_window() else {
        return;
    };
    let mut cursor = POINT::default();
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        return;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(from_handle(hwnd), &mut rect) }.is_err() {
        return;
    }
    let state = DragState {
        hwnd,
        offset_x: cursor.x - rect.left,
        offset_y: cursor.y - rect.top,
    };
    if let Ok(mut guard) = DRAG.lock() {
        *guard = Some(state);
    }
    // Захват мыши: Slint отдаёт `moved` и за пределами окна, но `SetCapture`
    // страхует от потери курсора на границе клиентской области.
    unsafe {
        SetCapture(from_handle(hwnd));
    }
}

/// Перемещение окна к текущей позиции курсора (вызывается на `moved`).
pub fn move_window() {
    let Ok(guard) = DRAG.lock() else {
        return;
    };
    let Some(state) = guard.as_ref() else {
        return;
    };
    let mut cursor = POINT::default();
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        return;
    }
    let x = cursor.x - state.offset_x;
    let y = cursor.y - state.offset_y;
    unsafe {
        let _ = SetWindowPos(
            from_handle(state.hwnd),
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Конец перетаскивания: отпускает захват мыши.
pub fn end_window_drag() {
    let state = DRAG.lock().ok().and_then(|mut guard| guard.take());
    if state.is_some() {
        unsafe {
            let _ = ReleaseCapture();
        }
    }
}

/// Снимает с окна стили стандартной рамки и заголовка.
///
/// winit 0.30 держит `WS_CAPTION | WS_BORDER | WS_SYSMENU` даже у окна без
/// декораций: так Windows сохраняет Aero Snap и системные анимации. Пока в
/// стиле есть `WS_CAPTION`, система во время интерактивного перемещения
/// (`SC_MOVE`, который запускает `WindowMoveArea`) рисует классический заголовок
/// поверх клиентской области — он выглядит как «Windows 95» и обрезается
/// регионом скругления. `WM_NCCALCSIZE` winit прячет рамку только в покое.
///
/// Окно фиксированного размера, поэтому `WS_THICKFRAME`/`WS_SYSMENU` ему не
/// нужны; `WS_POPUP` + `WS_VISIBLE` + `WS_EX_APPWINDOW` (его ставит winit)
/// сохраняют окно на панели задач. Функция идемпотентна: повторный вызов
/// меняет стиль только если winit вернул декорации (например, после показа из
/// трея).
fn apply_frameless_style(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let desired = frameless_style(style);
    if desired == style {
        return false;
    }
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, desired as isize);
        // `SWP_FRAMECHANGED` заставляет Windows пересчитать не-клиентскую
        // область; без него старый заголовок остаётся в кэше.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
    // После смены стиля регион мог сброситься — пересоздаём его в
    // `apply_round_region`.
    REGION_SIZE.store(0, Ordering::Relaxed);
    true
}

/// Стиль окна без рамки: `WS_POPUP` и без декораций, но с сохранением
/// `WS_VISIBLE`/`WS_MINIMIZEBOX`/`WS_CLIP*`.
fn frameless_style(style: u32) -> u32 {
    let decorations = WS_CAPTION.0 | WS_BORDER.0 | WS_DLGFRAME.0 | WS_SYSMENU.0 | WS_THICKFRAME.0;
    (style & !decorations) | WS_POPUP.0
}

/// Скруглённые углы окна.
///
/// `Window.background` в Slint берётся из fluent-темы (`#FAFAFA` в светлой
/// теме Windows), а software-рендерер выводит кадр с непрозрачной альфой,
/// поэтому углы за `Rectangle { border-radius: 14px }` заливались светлым.
/// Скругление делается так:
/// 1. DWM-атрибуты — рамка и заголовок красятся в фон приложения `#101216`,
///    `DWMWA_WINDOW_CORNER_PREFERENCE = ROUND` как запасной вариант;
/// 2. `SetWindowRgn` — точный радиус 14 px из макета. Регион отсекает всё,
///    что за пределами закругления, поэтому светлого угла не остаётся ни в
///    светлой, ни в тёмной теме.
fn apply_window_rounding() -> Result<(), Win32Error> {
    let hwnd = from_handle(find_window().ok_or(Win32Error::WindowNotFound)?);
    set_dwm_attributes(hwnd);
    apply_round_region(hwnd)
}

fn set_dwm_attributes(hwnd: HWND) {
    // DWM не должен рисовать не-клиентскую область: у окна кастомный заголовок,
    // а кэшированная рамка/заголовок проявляются при потере фокуса и переключении
    // приложений. В SDK `DWMNCRP_DISABLED = 2`; константа крейта `windows`
    // в этой версии перепутана с `DWMNCRP_ENABLED`, поэтому значение задано явно.
    let policy = 2i32;
    if let Err(error) = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &policy as *const i32 as *const c_void,
            std::mem::size_of_val(&policy) as u32,
        )
    } {
        debug!(stage = "win32.dwm_attr_failed", attribute = 2, error = ?error.code());
    }
    // Без DWM-анимаций окно не показывает устаревший кадр с заголовком при
    // активации/деактивации.
    let transitions_disabled = 1i32;
    if let Err(error) = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &transitions_disabled as *const i32 as *const c_void,
            std::mem::size_of_val(&transitions_disabled) as u32,
        )
    } {
        debug!(stage = "win32.dwm_attr_failed", attribute = 3, error = ?error.code());
    }
    let preference = DWMWCP_ROUND.0;
    let border = app_background_color();
    if let Err(error) = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const i32 as *const c_void,
            std::mem::size_of_val(&preference) as u32,
        )
    } {
        debug!(stage = "win32.dwm_attr_failed", attribute = 33, error = ?error.code());
    }
    for attribute in [DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR] {
        if let Err(error) = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &border as *const u32 as *const c_void,
                std::mem::size_of_val(&border) as u32,
            )
        } {
            // Windows 10 не знает DWMWA_CAPTION_COLOR (Windows 11 знает).
            debug!(stage = "win32.dwm_attr_failed", attribute = attribute.0, error = ?error.code());
        }
    }
}

/// Регион окна по текущему размеру. Повторный вызов на том же размере —
/// no-op (регион не пересоздаётся, окно не перерисовывается).
fn apply_round_region(hwnd: HWND) -> Result<(), Win32Error> {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return Err(Win32Error::WindowNotFound);
    }
    let width = (rect.right - rect.left).max(0) as u32;
    let height = (rect.bottom - rect.top).max(0) as u32;
    if width < WINDOW_RADIUS * 2 || height < WINDOW_RADIUS * 2 {
        return Err(Win32Error::Region);
    }
    let packed = (u64::from(width) << 32) | u64::from(height);
    if REGION_SIZE.load(Ordering::Relaxed) == packed {
        return Ok(());
    }

    let diameter = 2 * radius_for_dpi(unsafe { GetDpiForWindow(hwnd) });
    // `+1`: у CreateRoundRectRgn правый/нижний край не входит в регион.
    let region = unsafe { CreateRoundRectRgn(0, 0, width as i32 + 1, height as i32 + 1, diameter, diameter) };
    if region.0.is_null() {
        return Err(Win32Error::Region);
    }
    if unsafe { SetWindowRgn(hwnd, Some(region), true) } == 0 {
        // Регион не принят окном — освобождаем сами, иначе утечка GDI-объекта.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
        return Err(Win32Error::Region);
    }
    // После успеха регионом владеет система, DeleteObject не нужен.
    REGION_SIZE.store(packed, Ordering::Relaxed);
    Ok(())
}

/// `COLORREF` (0x00BBGGRR) из `#101216`: R=0x10, G=0x12, B=0x16.
const fn app_background_color() -> u32 {
    0x0016_1210
}

/// Принудительно сбрасывает кэш не-клиентской рамки после смены активации.
///
/// DWM запоминает рамку/заголовок на момент создания окна. Даже после снятия
/// `WS_CAPTION` при потере фокуса может мелькнуть старый заголовок; `SWP_FRAMECHANGED`
/// вместе с повторным `DWMNCRP_DISABLED` очищает этот кэш.
fn force_frame_refresh(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
    set_dwm_attributes(hwnd);
    REGION_SIZE.store(0, Ordering::Relaxed);
}

/// Идемпотентная настройка окна: иконка (один раз на HWND) и скругление
/// (повторно при смене размера или пересоздании окна).
///
/// Возвращает `true`, если окно найдено: вызывающий (таймер в `ui::shell`)
/// перестаёт опрашивать сразу после этого. Нативное окно создаётся уже внутри
/// event loop, поэтому до его старта вызов возвращает `false`.
pub fn configure_window() -> bool {
    let Some(hwnd) = find_window() else {
        return false;
    };
    let handle = from_handle(hwnd);
    if apply_frameless_style(handle) || FRAMELESS_HWND.load(Ordering::Relaxed) != hwnd {
        FRAMELESS_HWND.store(hwnd, Ordering::Relaxed);
        info!(stage = "win32.frameless_style_applied");
    }
    // Смена foreground — активация/деактивация окна: сбрасываем DWM-рамку,
    // иначе на верхней кромке появляется классический заголовок.
    let foreground = unsafe { GetForegroundWindow() }.0 as isize;
    if FOREGROUND_HWND.swap(foreground, Ordering::Relaxed) != foreground {
        force_frame_refresh(handle);
    }
    if ICON_HWND.load(Ordering::Relaxed) != hwnd {
        match fix_window_icon() {
            Ok(()) => {
                ICON_HWND.store(hwnd, Ordering::Relaxed);
                info!(stage = "win32.icon_applied", resource = ICON_RESOURCE_ID);
            }
            Err(error) => warn!(stage = "win32.icon_failed", error = %error),
        }
    }
    match apply_window_rounding() {
        Ok(()) => debug!(stage = "win32.dwm_rounding_applied"),
        Err(error) => debug!(stage = "win32.dwm_rounding_failed", error = %error),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frameless_style_drops_caption_and_keeps_popup() {
        // Типичный стиль winit для окна без декораций: WS_VISIBLE |
        // WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_CAPTION | WS_SYSMENU |
        // WS_MINIMIZEBOX.
        let winit_style = 0x16CA_0000u32;
        let style = frameless_style(winit_style);
        assert_eq!(style & WS_CAPTION.0, 0);
        assert_eq!(style & WS_BORDER.0, 0);
        assert_eq!(style & WS_SYSMENU.0, 0);
        assert_eq!(style & WS_THICKFRAME.0, 0);
        assert_ne!(style & WS_POPUP.0, 0);
        assert_ne!(style & WS_VISIBLE.0, 0);
        assert_ne!(style & 0x0002_0000, 0, "minimize box must survive");
        // Идемпотентность: повторная нормализация ничего не меняет.
        assert_eq!(frameless_style(style), style);
    }

    #[test]
    fn app_background_is_colorref_of_101216() {
        assert_eq!(app_background_color(), 0x0016_1210);
    }

    #[test]
    fn small_icon_follows_dpi() {
        assert_eq!(small_icon_size(0), 16);
        assert_eq!(small_icon_size(96), 16);
        assert_eq!(small_icon_size(120), 20);
        assert_eq!(small_icon_size(144), 24);
        assert_eq!(small_icon_size(192), 32);
        assert_eq!(small_icon_size(384), 32);
    }

    #[test]
    fn radius_follows_dpi() {
        assert_eq!(radius_for_dpi(0), 14);
        assert_eq!(radius_for_dpi(96), 14);
        assert_eq!(radius_for_dpi(120), 18);
        assert_eq!(radius_for_dpi(144), 21);
        assert_eq!(radius_for_dpi(192), 28);
    }

    #[test]
    fn make_int_resource_passes_id_in_pointer() {
        assert_eq!(make_int_resource(1).0 as usize, 1);
    }

    #[test]
    fn app_id_is_dotted_and_plain() {
        assert!(APP_USER_MODEL_ID.contains('.'));
        assert!(!APP_USER_MODEL_ID.contains('\\'));
    }

    #[test]
    fn error_display_is_stable() {
        assert_eq!(
            Win32Error::WindowNotFound.to_string(),
            "window of the current process not found"
        );
        assert_eq!(
            Win32Error::IconResource.to_string(),
            "icon resource #1 is missing from the exe"
        );
    }
}
