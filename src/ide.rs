//! Определение активности IDE: процессы, разбор заголовков, приоритет.
//!
//! Legacy-дефект: ветка `rustrover` в `PlatformFromSource` недостижима, потому
//! что процесса нет в `IsDevelopmentProcess`. Здесь RustRover добавлен в список
//! процессов, а `development_platform_for_process` его распознаёт.

use std::sync::OnceLock;

use regex::Regex;

use crate::model::{MediaKind, Track};
use crate::platform::Platform;
use crate::windows::window::WindowInfo;

/// Процессы IDE (без `.exe`, в нижнем регистре).
///
/// `code - insiders` добавлен сверх legacy-списка: реальное имя процесса VS Code
/// Insiders содержит пробелы и дефисы, и старая регулярка его не ловила.
pub const DEVELOPMENT_PROCESSES: [&str; 25] = [
    "code",
    "code-insiders",
    "code - insiders",
    "idea",
    "idea64",
    "pycharm",
    "pycharm64",
    "webstorm",
    "webstorm64",
    "rustrover",
    "rustrover64",
    "rider",
    "rider64",
    "clion",
    "clion64",
    "goland",
    "goland64",
    "phpstorm",
    "phpstorm64",
    "rubymine",
    "rubymine64",
    "datagrip",
    "datagrip64",
    "studio",
    "studio64",
];

const JETBRAINS_SUFFIXES: [&str; 22] = [
    " - IntelliJ IDEA",
    " - Android Studio",
    " - PyCharm",
    " - WebStorm",
    " - RustRover",
    " - Rider",
    " - CLion",
    " - GoLand",
    " - PhpStorm",
    " - RubyMine",
    " - DataGrip",
    " – IntelliJ IDEA",
    " – Android Studio",
    " – PyCharm",
    " – WebStorm",
    " – RustRover",
    " – Rider",
    " – CLion",
    " – GoLand",
    " – PhpStorm",
    " – RubyMine",
    " – DataGrip",
];

const CODE_SUFFIXES: [&str; 4] = [
    " - Visual Studio Code",
    " - Visual Studio Code - Insiders",
    " — Visual Studio Code",
    " — Visual Studio Code - Insiders",
];

/// Разобранный заголовок IDE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevelopmentTitle {
    pub file: String,
    pub project: String,
    pub ide: String,
}

fn separator_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\s+[—–-]\s+").expect("static title separator regex"))
}

pub fn is_development_process(process: &str) -> bool {
    let process = process.trim().to_lowercase();
    DEVELOPMENT_PROCESSES.contains(&process.as_str())
}

/// Платформа по процессу IDE.
pub fn development_platform_for_process(process: &str) -> Option<Platform> {
    let process = process.trim().to_lowercase();
    if !is_development_process(&process) {
        return None;
    }
    if process.starts_with("code") {
        return Some(Platform::VsCode);
    }
    let platform = if process.starts_with("pycharm") {
        Platform::PyCharm
    } else if process.starts_with("webstorm") {
        Platform::WebStorm
    } else if process.starts_with("rustrover") {
        Platform::RustRover
    } else if process.starts_with("clion") {
        Platform::Clion
    } else if process.starts_with("goland") {
        Platform::GoLand
    } else if process.starts_with("phpstorm") {
        Platform::PhpStorm
    } else if process.starts_with("rider") {
        Platform::Rider
    } else if process.starts_with("rubymine") {
        Platform::RubyMine
    } else if process.starts_with("datagrip") {
        Platform::DataGrip
    } else if process.starts_with("studio") {
        Platform::AndroidStudio
    } else {
        Platform::IntelliJ
    };
    Some(platform)
}

/// Разбор заголовка `Project — File — IDE` / `File — Project - IDE`.
pub fn parse_development_title(process: &str, title: &str) -> DevelopmentTitle {
    let mut value = title.trim().to_string();
    let code = process.trim().to_lowercase().starts_with("code");
    let mut ide = if code {
        "Visual Studio Code".to_string()
    } else {
        "JetBrains IDE".to_string()
    };
    let suffixes: &[&str] = if code { &CODE_SUFFIXES } else { &JETBRAINS_SUFFIXES };
    for suffix in suffixes {
        if value.to_lowercase().ends_with(&suffix.to_lowercase()) {
            ide = suffix.trim_start_matches([' ', '-', '—', '–']).trim().to_string();
            let keep = value.len().saturating_sub(suffix.len());
            value = value[..keep].trim().to_string();
            break;
        }
    }
    let parts: Vec<&str> = separator_pattern()
        .split(&value)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() >= 2 {
        DevelopmentTitle {
            file: parts[0].to_string(),
            project: parts[parts.len() - 1].to_string(),
            ide,
        }
    } else {
        DevelopmentTitle {
            file: value.clone(),
            project: value,
            ide,
        }
    }
}

/// Окно IDE: foreground-окно приоритетно, затем остальные в z-порядке.
pub fn development_window(windows: &[WindowInfo]) -> Option<&WindowInfo> {
    windows
        .iter()
        .filter(|window| is_development_process(&window.process) && !window.title.trim().is_empty())
        .max_by_key(|window| window.foreground)
}

/// IDE побеждает, если оно foreground или если нет реально играющей медиа-сессии.
pub fn prefer_development(is_development_foreground: bool, has_playing_media: bool) -> bool {
    is_development_foreground || !has_playing_media
}

/// Собирает трек IDE из окна.
pub fn development_track(window: &WindowInfo) -> Option<Track> {
    let platform = development_platform_for_process(&window.process)?;
    let parsed = parse_development_title(&window.process, &window.title);
    if parsed.file.trim().is_empty() && parsed.project.trim().is_empty() {
        return None;
    }
    let title = if parsed.file.trim().is_empty() {
        parsed.project.clone()
    } else {
        parsed.file.clone()
    };
    let session_key = format!(
        "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
        window.process,
        parsed.project,
        parsed.file,
        parsed.ide,
        platform.key()
    );
    Some(Track {
        title,
        artist: parsed.project,
        album: Some(parsed.ide),
        platform,
        kind: MediaKind::Development,
        source: window.process.clone(),
        source_group: Some(window.process.clone()),
        session_key,
        source_url: None,
        site: None,
        source_context: None,
        artwork_url: None,
        position_ms: 0,
        duration_ms: 0,
        paused: false,
        foreground: window.foreground,
        live: false,
    })
}

/// Текущая IDE-активность из перечисления окон.
pub fn read_development_current(windows: &[WindowInfo]) -> Option<Track> {
    development_window(windows).and_then(development_track)
}

/// Foreground-окно принадлежит IDE.
pub fn is_development_foreground(windows: &[WindowInfo]) -> bool {
    windows
        .iter()
        .find(|window| window.foreground)
        .is_some_and(|window| is_development_process(&window.process))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_self_test_title_cases_parse() {
        let cases = [
            (
                "Code",
                "main.ts — Actify - Visual Studio Code",
                "main.ts",
                "Actify",
            ),
            ("idea64", "Main.kt – Actify – IntelliJ IDEA", "Main.kt", "Actify"),
        ];
        for (process, title, file, project) in cases {
            let parsed = parse_development_title(process, title);
            assert_eq!(parsed.file, file, "{title}");
            assert_eq!(parsed.project, project, "{title}");
        }
    }

    #[test]
    fn ide_names_are_extracted_from_titles() {
        let parsed = parse_development_title("idea64", "Main.kt – Actify – IntelliJ IDEA");
        assert_eq!(parsed.ide, "IntelliJ IDEA");
        let parsed = parse_development_title("pycharm64", "train.py – ml – PyCharm");
        assert_eq!(parsed.ide, "PyCharm");
        assert_eq!(parsed.file, "train.py");
        assert_eq!(parsed.project, "ml");
        let parsed = parse_development_title("Code", "main.ts — Actify");
        assert_eq!(parsed.ide, "Visual Studio Code");
    }

    #[test]
    fn single_part_title_is_file_and_project() {
        let parsed = parse_development_title("idea64", "Actify");
        assert_eq!(parsed.file, "Actify");
        assert_eq!(parsed.project, "Actify");
        assert_eq!(parsed.ide, "JetBrains IDE");
        let parsed = parse_development_title("code", "  ");
        assert_eq!(parsed.file, "");
        assert_eq!(parsed.project, "");
    }

    #[test]
    fn rustrover_is_reachable_unlike_legacy() {
        assert!(is_development_process("rustrover64"));
        assert_eq!(
            development_platform_for_process("rustrover64"),
            Some(Platform::RustRover)
        );
        let parsed = parse_development_title("rustrover64", "lib.rs – Actify – RustRover");
        assert_eq!(parsed.ide, "RustRover");
        assert_eq!(parsed.file, "lib.rs");
        assert_eq!(parsed.project, "Actify");
    }

    #[test]
    fn process_to_platform_mapping_covers_all_ides() {
        let cases = [
            ("code", Platform::VsCode),
            ("Code - Insiders", Platform::VsCode),
            ("idea64", Platform::IntelliJ),
            ("pycharm64", Platform::PyCharm),
            ("webstorm", Platform::WebStorm),
            ("rustrover", Platform::RustRover),
            ("clion64", Platform::Clion),
            ("goland64", Platform::GoLand),
            ("phpstorm64", Platform::PhpStorm),
            ("rider64", Platform::Rider),
            ("rubymine64", Platform::RubyMine),
            ("datagrip64", Platform::DataGrip),
            ("studio64", Platform::AndroidStudio),
        ];
        for (process, expected) in cases {
            assert_eq!(
                development_platform_for_process(process),
                Some(expected),
                "{process}"
            );
        }
        assert_eq!(development_platform_for_process("chrome"), None);
        assert_eq!(development_platform_for_process("spotify"), None);
    }

    #[test]
    fn development_priority_prefers_foreground_or_silence() {
        assert!(prefer_development(true, true));
        assert!(prefer_development(true, false));
        assert!(prefer_development(false, false));
        assert!(!prefer_development(false, true));
    }

    fn window(process: &str, title: &str, foreground: bool) -> WindowInfo {
        WindowInfo {
            handle: 1,
            title: title.to_string(),
            class_name: "SunAwtFrame".to_string(),
            process: process.to_string(),
            foreground,
        }
    }

    #[test]
    fn development_window_prefers_foreground_instance() {
        let windows = vec![
            window("chrome", "Tab", false),
            window("idea64", "A.kt – One – IntelliJ IDEA", false),
            window("pycharm64", "B.py – Two – PyCharm", true),
        ];
        let selected = development_window(&windows).expect("window");
        assert_eq!(selected.process, "pycharm64");
        assert!(is_development_foreground(&windows));
        assert!(!is_development_foreground(&windows[..2]));
    }

    #[test]
    fn development_track_has_zero_progress_and_project_artist() {
        let item = window("idea64", "Main.kt – Actify – IntelliJ IDEA", true);
        let track = development_track(&item).expect("track");
        assert_eq!(track.title, "Main.kt");
        assert_eq!(track.artist, "Actify");
        assert_eq!(track.album.as_deref(), Some("IntelliJ IDEA"));
        assert_eq!(track.platform, Platform::IntelliJ);
        assert_eq!(track.kind, MediaKind::Development);
        assert_eq!(track.position_ms, 0);
        assert_eq!(track.duration_ms, 0);
        assert!(!track.paused);
        assert!(track.foreground);
        assert!(track.session_key.contains("Actify"));

        let empty = window("idea64", "", true);
        assert!(development_track(&empty).is_none());
        let non_ide = window("chrome", "Tab", true);
        assert!(development_track(&non_ide).is_none());
    }

    #[test]
    fn development_tracks_survive_missing_project_segment() {
        let item = window("code", "main.rs - Visual Studio Code", false);
        let track = development_track(&item).expect("track");
        assert_eq!(track.title, "main.rs");
        assert_eq!(track.artist, "main.rs");
        assert_eq!(track.album.as_deref(), Some("Visual Studio Code"));
    }
}
