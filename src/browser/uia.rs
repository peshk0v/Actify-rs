//! UI Automation: адресная строка и заголовки вкладок браузерного окна.
//!
//! COM-обход (ControlView ≤ 7, RawView ≤ 10) собирает плоский список элементов,
//! а выбор адреса/вкладок выполняется чистыми функциями — их можно покрыть
//! тестами без запущенного браузера.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use ::windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationSelectionItemPattern,
    IUIAutomationTreeWalker, IUIAutomationValuePattern, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_SelectionItemPatternId, UIA_TabItemControlTypeId, UIA_ValuePatternId,
};

use crate::detect::normalize_browser_url;

/// Максимальная глубина ControlView (как в legacy bridge).
pub const CONTROL_VIEW_DEPTH: i32 = 7;
/// Максимальная глубина RawView.
pub const RAW_VIEW_DEPTH: i32 = 10;
/// Бюджет обхода одного окна: UIA-вызовы синхронные, поэтому зависший
/// провайдер ограничивается дедлайном между элементами.
pub const UIA_BUDGET: Duration = Duration::from_millis(120);
/// Предохранитель от патологических деревьев UIA.
const MAX_ELEMENTS: usize = 4000;
const MAX_CHILDREN: usize = 512;

/// Снимок элемента UIA, нужный для адреса и вкладок.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawElement {
    pub control_type: i32,
    pub automation_id: String,
    pub name: String,
    pub value: Option<String>,
    pub selected: Option<bool>,
}

fn edit_type() -> i32 {
    UIA_EditControlTypeId.0
}

fn combo_box_type() -> i32 {
    UIA_ComboBoxControlTypeId.0
}

fn tab_item_type() -> i32 {
    UIA_TabItemControlTypeId.0
}

fn document_type() -> i32 {
    UIA_DocumentControlTypeId.0
}

fn is_edit_like(control_type: i32) -> bool {
    control_type == edit_type() || control_type == combo_box_type()
}

/// Является ли элемент «адресной строкой» по AutomationId/имени.
pub fn is_address_field(element: &RawElement) -> bool {
    let name = element.name.to_lowercase();
    element.automation_id.eq_ignore_ascii_case("addressEditBox")
        || name.contains("address")
        || name.contains("адрес")
        || name.contains("search")
        || name.contains("поиск")
}

/// URL из адресной строки.
///
/// Chromium не даёт стабильной локализованной метки омнибокса, поэтому валидный
/// URL считается более сильным свидетельством, чем имя элемента: сначала
/// ищется размеченное поле, затем первый валидный URL, затем RawView.
pub fn address_bar_url(control: &[RawElement], raw: &[RawElement]) -> Option<String> {
    let mut candidate: Option<String> = None;
    for element in control {
        if !is_edit_like(element.control_type) {
            continue;
        }
        let Some(value) = element.value.as_deref() else {
            continue;
        };
        let Some(normalized) = normalize_browser_url(value) else {
            continue;
        };
        if is_address_field(element) {
            return Some(normalized);
        }
        if candidate.is_none() {
            candidate = Some(normalized);
        }
    }
    if candidate.is_some() {
        return candidate;
    }
    for element in raw {
        if !is_edit_like(element.control_type) {
            continue;
        }
        if let Some(normalized) = element.value.as_deref().and_then(normalize_browser_url) {
            return Some(normalized);
        }
    }
    None
}

fn is_memory_warning(value: &str) -> bool {
    let value = value.to_lowercase();
    (value.contains("uses") || value.contains("использует"))
        && (value.contains("memory") || value.contains("памят"))
}

/// Заголовки вкладок: сначала выбранные, затем остальные; без дублей и
/// предупреждений «использует много памяти».
pub fn tab_titles(control: &[RawElement], raw: &[RawElement], root_name: &str) -> Vec<String> {
    let mut tabs: Vec<&RawElement> = control
        .iter()
        .chain(raw.iter())
        .filter(|element| element.control_type == tab_item_type())
        .collect();
    if tabs.is_empty() {
        let root_name = root_name.trim();
        return if root_name.is_empty() {
            Vec::new()
        } else {
            vec![root_name.to_string()]
        };
    }
    tabs.sort_by_key(|element| !element.selected.unwrap_or(false));
    let mut titles: Vec<String> = Vec::new();
    for element in tabs {
        let name = element.name.trim();
        if name.is_empty() || is_memory_warning(name) {
            continue;
        }
        if titles
            .iter()
            .any(|existing| existing.to_lowercase() == name.to_lowercase())
        {
            continue;
        }
        titles.push(name.to_string());
    }
    if titles.is_empty() {
        let root_name = root_name.trim();
        if !root_name.is_empty() {
            titles.push(root_name.to_string());
        }
    }
    titles
}

fn automation() -> Option<IUIAutomation> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(
            &CUIAutomation,
            None::<&::windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
        .ok()
    }
}

fn snapshot(element: &IUIAutomationElement, control_type: i32) -> RawElement {
    let automation_id = unsafe { element.CurrentAutomationId() }
        .map(|value| value.to_string())
        .unwrap_or_default();
    let name = unsafe { element.CurrentName() }
        .map(|value| value.to_string())
        .unwrap_or_default();
    let value = unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
        .ok()
        .and_then(|pattern| unsafe { pattern.CurrentValue() }.ok())
        .map(|value| value.to_string());
    let selected = unsafe {
        element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
    }
    .ok()
    .and_then(|pattern| unsafe { pattern.CurrentIsSelected() }.ok())
    .map(|value| value.as_bool());
    RawElement {
        control_type,
        automation_id,
        name,
        value,
        selected,
    }
}

fn walk(
    walker: &IUIAutomationTreeWalker,
    root: &IUIAutomationElement,
    max_depth: i32,
    budget: Duration,
) -> Vec<RawElement> {
    let deadline = Instant::now() + budget;
    let mut elements = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<(IUIAutomationElement, i32)> = vec![(root.clone(), 0)];
    while let Some((element, depth)) = stack.pop() {
        if elements.len() >= MAX_ELEMENTS || Instant::now() >= deadline {
            break;
        }
        let control_type = unsafe { element.CurrentControlType() }
            .map(|value| value.0)
            .unwrap_or_default();
        if depth > 0 {
            let snapshot = snapshot(&element, control_type);
            let key = (
                snapshot.control_type,
                snapshot.automation_id.clone(),
                snapshot.name.clone(),
            );
            if seen.insert(key) {
                elements.push(snapshot);
            }
        }
        if depth >= max_depth || control_type == document_type() {
            continue;
        }
        let mut children = Vec::new();
        if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&element) } {
            loop {
                children.push(child.clone());
                if children.len() >= MAX_CHILDREN || Instant::now() >= deadline {
                    break;
                }
                match unsafe { walker.GetNextSiblingElement(&child) } {
                    Ok(next) => child = next,
                    Err(_) => break,
                }
            }
        }
        for child in children.into_iter().rev() {
            stack.push((child, depth + 1));
        }
    }
    elements
}

/// Читает адресную строку и вкладки окна. Ошибки UIA не фатальны: возвращается
/// пустой результат, как в legacy bridge.
pub fn read_window(handle: i64) -> (Option<String>, Vec<String>) {
    let Some(automation) = automation() else {
        return (None, Vec::new());
    };
    let hwnd = HWND(handle as *mut core::ffi::c_void);
    let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
        return (None, Vec::new());
    };
    let Ok(control_walker) = (unsafe { automation.ControlViewWalker() }) else {
        return (None, Vec::new());
    };
    let control = walk(&control_walker, &root, CONTROL_VIEW_DEPTH, UIA_BUDGET);
    let raw = match unsafe { automation.RawViewWalker() } {
        Ok(walker) => walk(&walker, &root, RAW_VIEW_DEPTH, UIA_BUDGET),
        Err(_) => Vec::new(),
    };
    let root_name = unsafe { root.CurrentName() }
        .map(|value| value.to_string())
        .unwrap_or_default();
    (
        address_bar_url(&control, &raw),
        tab_titles(&control, &raw, &root_name),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(control_type: i32, automation_id: &str, name: &str, value: Option<&str>) -> RawElement {
        RawElement {
            control_type,
            automation_id: automation_id.to_string(),
            name: name.to_string(),
            value: value.map(str::to_string),
            selected: None,
        }
    }

    fn tab(name: &str, selected: bool) -> RawElement {
        RawElement {
            selected: Some(selected),
            ..element(tab_item_type(), "", name, None)
        }
    }

    #[test]
    fn address_field_is_preferred_over_other_edit_fields() {
        let control = vec![
            element(edit_type(), "searchBox", "Search", Some("some page text")),
            element(edit_type(), "addressEditBox", "", Some("music.yandex.ru/home")),
        ];
        assert_eq!(
            address_bar_url(&control, &[]).as_deref(),
            Some("https://music.yandex.ru/home")
        );
    }

    #[test]
    fn first_valid_url_wins_when_label_is_missing() {
        let control = vec![
            element(edit_type(), "pageSearch", "", Some("query")),
            element(combo_box_type(), "", "", Some("vkvideo.ru/video-123")),
        ];
        assert_eq!(
            address_bar_url(&control, &[]).as_deref(),
            Some("https://vkvideo.ru/video-123")
        );
    }

    #[test]
    fn raw_view_is_a_fallback_for_virtualized_chrome() {
        let raw = vec![element(edit_type(), "", "", Some("kick.com/channel"))];
        assert_eq!(
            address_bar_url(&[], &raw).as_deref(),
            Some("https://kick.com/channel")
        );
        assert_eq!(address_bar_url(&[], &[]), None);
    }

    #[test]
    fn selected_tab_comes_first_and_duplicates_are_removed() {
        let control = vec![
            tab("Background", false),
            tab("Active — Яндекс Музыка", true),
            tab("ACTIVE — ЯНДЕКС МУЗЫКА", false),
        ];
        assert_eq!(
            tab_titles(&control, &[], ""),
            vec!["Active — Яндекс Музыка".to_string(), "Background".to_string()]
        );
    }

    #[test]
    fn memory_warning_tabs_are_filtered() {
        let control = vec![
            tab("Tab uses a lot of memory", false),
            tab("Вкладка использует много памяти", false),
            tab("Real tab", true),
        ];
        assert_eq!(tab_titles(&control, &[], ""), vec!["Real tab".to_string()]);
    }

    #[test]
    fn root_name_is_used_when_no_tabs_are_exposed() {
        assert_eq!(
            tab_titles(&[], &[], "  SoundCloud — Google Chrome  "),
            vec!["SoundCloud — Google Chrome".to_string()]
        );
        assert!(tab_titles(&[], &[], "   ").is_empty());
    }

    #[test]
    fn address_field_detection_supports_russian_labels() {
        let russian = element(edit_type(), "", "Адресная строка", None);
        assert!(is_address_field(&russian));
        let search = element(edit_type(), "", "Поиск в интернете", None);
        assert!(is_address_field(&search));
        let plain = element(edit_type(), "", "Editor", None);
        assert!(!is_address_field(&plain));
    }
}
