use ::windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use ::windows::core::HSTRING;
use serde::Serialize;

#[derive(Debug, Default, Clone, Serialize)]
pub struct WindowsVersion {
    pub product_name: Option<String>,
    pub display_version: Option<String>,
    pub build: Option<String>,
}

pub fn windows_version() -> WindowsVersion {
    let mut key = HKEY::default();
    let path = HSTRING::from(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let status = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, KEY_READ, &mut key) };
    if status.0 != 0 {
        return WindowsVersion::default();
    }
    let version = WindowsVersion {
        product_name: read_string(key, "ProductName"),
        display_version: read_string(key, "DisplayVersion"),
        build: read_string(key, "CurrentBuildNumber"),
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    version
}

fn read_string(key: HKEY, name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;
    let status = unsafe { RegQueryValueExW(key, &name, None, Some(&mut kind), None, Some(&mut size)) };
    if status.0 != 0 || kind != REG_SZ || size == 0 || size > 8192 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    let status = unsafe {
        RegQueryValueExW(
            key,
            &name,
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr()),
            Some(&mut size),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let units: Vec<u16> = buffer[..size as usize]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .take_while(|value| *value != 0)
        .collect();
    let text = String::from_utf16_lossy(&units);
    let text = text.trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

pub fn is_windows_11(version: &WindowsVersion) -> Option<bool> {
    let build: u32 = version.build.as_deref()?.parse().ok()?;
    Some(build >= 22_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_11_is_derived_from_build_number() {
        let version = WindowsVersion {
            build: Some("22631".to_string()),
            ..WindowsVersion::default()
        };
        assert_eq!(is_windows_11(&version), Some(true));
        let legacy = WindowsVersion {
            build: Some("19045".to_string()),
            ..WindowsVersion::default()
        };
        assert_eq!(is_windows_11(&legacy), Some(false));
        assert_eq!(is_windows_11(&WindowsVersion::default()), None);
    }
}
