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

/// Включает или выключает автозапуск. Возвращает `true`, если значение записано.
pub fn apply(enabled: bool, exe: &str, hidden: bool) -> bool {
    let Some(key) = open_run_key(KEY_SET_VALUE | KEY_QUERY_VALUE) else {
        warn!(stage = "autostart.key_unavailable");
        return false;
    };
    let mut wrote = true;
    if enabled {
        for legacy in LEGACY_RUN_VALUES {
            if delete_value(key, legacy) {
                info!(stage = "autostart.legacy_removed", name = legacy);
            }
        }
        if exe.trim().is_empty() || !std::path::Path::new(exe).exists() {
            warn!(stage = "autostart.exe_missing", exe = exe);
            wrote = false;
        } else {
            wrote = write_value(key, RUN_VALUE, &command_line(exe, hidden));
            if !wrote {
                warn!(stage = "autostart.write_failed", name = RUN_VALUE);
            }
        }
    } else {
        for legacy in LEGACY_RUN_VALUES {
            delete_value(key, legacy);
        }
        delete_value(key, RUN_VALUE);
        debug!(stage = "autostart.disabled");
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    wrote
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

/// `true`, если автозапуск уже включён и указывает на `exe`.
pub fn matches(exe: &str) -> bool {
    current().is_some_and(|value| value.contains(exe))
}

/// Экранирование не нужно: путь передаётся в кавычках, но кавычки внутри пути запрещены.
pub fn sanitized_exe(exe: &str) -> Option<&str> {
    if exe.contains('"') { None } else { Some(exe) }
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
    }

    #[test]
    fn run_value_names_stay_stable() {
        assert_eq!(RUN_VALUE, "Actify-rs");
        assert!(LEGACY_RUN_VALUES.contains(&"Actify"));
        assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    }
}
