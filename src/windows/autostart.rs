//! Автозапуск вместе с Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! Legacy `applyLoginItemSetting` сначала удалял старые записи `Actify`/`electron`,
//! затем создавал каноническую запись. Здесь то же самое, но удаляются только
//! известные legacy-имена, а команда реестра дополнительно проверяется перед
//! записью. Значение: `"<путь>" --hidden` (флаг нужен для запуска в трее).

use ::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use ::windows::core::HSTRING;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// Значение, которое пишет Actify-rs.
pub const RUN_VALUE: &str = "Actify-rs";
/// Значения, которые могли оставить legacy-сборки Electron.
pub const LEGACY_RUN_VALUES: [&str; 3] = ["Actify", "electron.app.Actify", "electron.app.Electron"];
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn open_run_key(access: REG_SAM_FLAGS) -> Option<HKEY> {
    let path = HSTRING::from(RUN_KEY);
    let mut key = HKEY::default();
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &path,
            Some(REG_OPTION_NON_VOLATILE.0),
            access,
            &mut key,
        )
    };
    (result == ERROR_SUCCESS).then_some(key)
}

fn write_value(key: HKEY, name: &str, value: &str) -> bool {
    let name = HSTRING::from(name);
    let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: Vec<u8> = data.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let result = unsafe { RegSetValueExW(key, &name, None, REG_SZ, Some(bytes.as_slice())) };
    result == ERROR_SUCCESS
}

fn delete_value(key: HKEY, name: &str) -> bool {
    let name = HSTRING::from(name);
    match unsafe { RegDeleteValueW(key, &name) } {
        ERROR_SUCCESS => true,
        ERROR_FILE_NOT_FOUND => false,
        _ => false,
    }
}

fn read_value(key: HKEY, name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let probe = unsafe { RegQueryValueExW(key, &name, None, Some(&mut kind), None, Some(&mut size)) };
    if probe != ERROR_SUCCESS || size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    let result = unsafe {
        RegQueryValueExW(
            key,
            &name,
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr()),
            Some(&mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let mut wide: Vec<u16> = Vec::with_capacity(buffer.len() / 2);
    for pair in buffer.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes(*pair);
        if unit == 0 {
            break;
        }
        wide.push(unit);
    }
    Some(String::from_utf16_lossy(&wide))
}

/// Команда автозапуска: путь к exe в кавычках и `--hidden` при запуске в трее.
pub fn command_line(exe: &str, hidden: bool) -> String {
    let mut command = format!("\"{exe}\"");
    if hidden {
        command.push_str(" --hidden");
    }
    command
}

/// Разобранное значение `Run`: путь и флаг `--hidden`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEntry {
    pub exe: String,
    pub hidden: bool,
}

/// Разбирает команду из реестра. Кавычки обязательны для путей с пробелами.
pub fn describe(value: &str) -> Option<RunEntry> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (exe, args) = if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = &rest[..end];
        let args = rest[end + 1..].trim();
        (exe, args)
    } else {
        match trimmed.split_once(char::is_whitespace) {
            Some((exe, args)) => (exe, args.trim()),
            None => (trimmed, ""),
        }
    };
    if exe.is_empty() {
        return None;
    }
    Some(RunEntry {
        exe: exe.to_string(),
        hidden: args
            .split_whitespace()
            .any(|arg| arg.eq_ignore_ascii_case("--hidden")),
    })
}

/// Совпадает ли значение с ожидаемым путём и режимом (пути Windows регистронезависимы).
pub fn points_to(value: &str, exe: &str, hidden: bool) -> bool {
    describe(value).is_some_and(|entry| entry.exe.eq_ignore_ascii_case(exe.trim()) && entry.hidden == hidden)
}

/// Portable-сборка сообщает свой путь через `PORTABLE_EXECUTABLE_FILE`;
/// автозапуск должен указывать на неё, а не на распакованный temp-файл.
pub fn target_executable() -> PathBuf {
    std::env::var_os("PORTABLE_EXECUTABLE_FILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_default()
}

/// Включает или выключает автозапуск. Возвращает `true`, если итоговое состояние верное.
pub fn apply(enabled: bool, exe: &str, hidden: bool) -> bool {
    let Some(exe) = sanitized_exe(exe.trim()) else {
        warn!(stage = "autostart.invalid_exe", exe = exe);
        return false;
    };
    let Some(key) = open_run_key(KEY_SET_VALUE | KEY_QUERY_VALUE) else {
        warn!(stage = "autostart.key_unavailable");
        return false;
    };

    // Legacy-сборки оставляли несколько записей; чистим их всегда, но только свои имена.
    for legacy in LEGACY_RUN_VALUES {
        if delete_value(key, legacy) {
            info!(stage = "autostart.legacy_removed", name = legacy);
        }
    }

    let mut ok = true;
    if enabled {
        if !Path::new(exe).is_file() {
            warn!(stage = "autostart.exe_missing", exe = exe);
            delete_value(key, RUN_VALUE);
            ok = false;
        } else {
            let command = command_line(exe, hidden);
            if !write_value(key, RUN_VALUE, &command) {
                warn!(stage = "autostart.write_failed", name = RUN_VALUE);
                ok = false;
            } else if !read_value(key, RUN_VALUE).is_some_and(|value| points_to(&value, exe, hidden)) {
                warn!(stage = "autostart.verify_failed", name = RUN_VALUE);
                ok = false;
            }
        }
    } else {
        delete_value(key, RUN_VALUE);
        debug!(stage = "autostart.disabled");
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    ok
}

/// Строка автозапуска, если она есть.
pub fn current() -> Option<String> {
    let key = open_run_key(KEY_QUERY_VALUE)?;
    let value = read_value(key, RUN_VALUE);
    unsafe {
        let _ = RegCloseKey(key);
    }
    value
}

/// `true`, если автозапуск уже включён и указывает на `exe` с нужным режимом.
pub fn matches(exe: &str, hidden: bool) -> bool {
    current().is_some_and(|value| points_to(&value, exe, hidden))
}

/// Удаляет устаревшую запись, если exe больше не существует.
pub fn prune_stale() -> bool {
    let Some(value) = current() else {
        return false;
    };
    let Some(entry) = describe(&value) else {
        return false;
    };
    if Path::new(&entry.exe).is_file() {
        return false;
    }
    let Some(key) = open_run_key(KEY_SET_VALUE) else {
        return false;
    };
    let removed = delete_value(key, RUN_VALUE);
    unsafe {
        let _ = RegCloseKey(key);
    }
    if removed {
        info!(stage = "autostart.stale_removed", exe = %entry.exe);
    }
    removed
}

/// Кавычки внутри пути запрещены: значение реестра иначе станет некорректным.
pub fn sanitized_exe(exe: &str) -> Option<&str> {
    if exe.trim().is_empty() || exe.contains('"') || exe.contains('\0') {
        None
    } else {
        Some(exe.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_the_exe_and_adds_hidden() {
        assert_eq!(
            command_line(r"C:\Program Files\Actify-rs\actify-rs.exe", false),
            "\"C:\\Program Files\\Actify-rs\\actify-rs.exe\""
        );
        assert_eq!(
            command_line(r"C:\a b\actify-rs.exe", true),
            "\"C:\\a b\\actify-rs.exe\" --hidden"
        );
    }

    #[test]
    fn exe_paths_with_quotes_are_rejected() {
        assert!(sanitized_exe(r"C:\ok\actify-rs.exe").is_some());
        assert!(sanitized_exe("C:\\bad\"path.exe").is_none());
        assert!(sanitized_exe("   ").is_none());
        assert!(sanitized_exe("C:\\nul\0path.exe").is_none());
    }

    #[test]
    fn registry_value_is_parsed_back() {
        let value = command_line(r"C:\Program Files\Actify-rs\actify-rs.exe", true);
        assert_eq!(
            describe(&value),
            Some(RunEntry {
                exe: r"C:\Program Files\Actify-rs\actify-rs.exe".to_string(),
                hidden: true,
            })
        );
        assert!(points_to(
            &value,
            r"c:\program files\actify-rs\ACTIFY-RS.EXE",
            true
        ));
        assert!(!points_to(
            &value,
            r"C:\Program Files\Actify-rs\actify-rs.exe",
            false
        ));
    }

    #[test]
    fn unquoted_and_legacy_values_are_understood() {
        let entry = describe(r"C:\Actify\Actify.exe").expect("entry");
        assert_eq!(entry.exe, r"C:\Actify\Actify.exe");
        assert!(!entry.hidden);
        assert!(describe("\"\"").is_none());
        assert!(describe("   ").is_none());
    }

    #[test]
    fn run_value_names_stay_stable() {
        assert_eq!(RUN_VALUE, "Actify-rs");
        assert!(LEGACY_RUN_VALUES.contains(&"Actify"));
        assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    }
}
