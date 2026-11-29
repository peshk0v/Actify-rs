use std::ffi::OsString;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PathError {
    #[error("переменная окружения {0} не задана")]
    MissingEnv(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub app_data: PathBuf,
    pub config_file: PathBuf,
    pub log_file: PathBuf,
    pub art_dir: PathBuf,
    pub temp_dir: PathBuf,
    pub legacy_config_file: PathBuf,
    pub legacy_sharemusic_dir: PathBuf,
}

impl AppPaths {
    pub fn new(app_data: PathBuf, temp_dir: PathBuf) -> Self {
        let config_file = app_data.join("config.json");
        let log_file = app_data.join("actify-debug.log");
        let art_dir = app_data.join("art");
        let legacy_config_file = app_data
            .parent()
            .map(|parent| parent.join("actify").join("config.json"))
            .unwrap_or_else(|| PathBuf::from("actify").join("config.json"));
        let legacy_sharemusic_dir = app_data
            .parent()
            .map(|parent| parent.join("sharemusic"))
            .unwrap_or_else(|| PathBuf::from("sharemusic"));
        Self {
            app_data,
            config_file,
            log_file,
            art_dir,
            temp_dir,
            legacy_config_file,
            legacy_sharemusic_dir,
        }
    }

    pub fn ensure_directories(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.app_data)?;
        std::fs::create_dir_all(&self.art_dir)?;
        Ok(())
    }
}

fn env_path(name: &'static str) -> Result<PathBuf, PathError> {
    match std::env::var_os(name) {
        Some(value) if !value.is_empty() => Ok(PathBuf::from(value)),
        _ => Err(PathError::MissingEnv(name)),
    }
}

pub fn resolve() -> Result<AppPaths, PathError> {
    let roaming = env_path("APPDATA")?;
    let temp = std::env::var_os("TEMP")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| roaming.join("Temp"));
    Ok(AppPaths::new(roaming.join("Actify-rs"), temp))
}

pub fn ensure_parent(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(parent) => std::fs::create_dir_all(parent),
        None => Ok(()),
    }
}

/// Каталог локальных обложек (SMTC thumbnail и скачанные файлы для UI).
///
/// Legacy хранил `current-art.jpg` рядом с мостом; здесь — общий временный
/// каталог, который не переживает перезапуск и не попадает в конфиг.
pub fn media_cache_dir() -> PathBuf {
    std::env::temp_dir().join("Actify-rs-media")
}

pub fn file_name_or_default(path: &Path, fallback: &str) -> String {
    path.file_name()
        .map(OsString::from)
        .map(|value| value.to_string_lossy().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_uses_roaming_appdata_and_temp() {
        let app_data = PathBuf::from(r"C:\Users\user\AppData\Roaming\Actify-rs");
        let temp_dir = PathBuf::from(r"C:\Users\user\AppData\Local\Temp");
        let paths = AppPaths::new(app_data.clone(), temp_dir.clone());
        assert_eq!(paths.config_file, app_data.join("config.json"));
        assert_eq!(paths.log_file, app_data.join("actify-debug.log"));
        assert_eq!(paths.art_dir, app_data.join("art"));
        assert_eq!(paths.temp_dir, temp_dir);
        assert_eq!(
            paths.legacy_config_file,
            PathBuf::from(r"C:\Users\user\AppData\Roaming\actify\config.json")
        );
        assert_eq!(
            paths.legacy_sharemusic_dir,
            PathBuf::from(r"C:\Users\user\AppData\Roaming\sharemusic")
        );
    }

    #[test]
    fn file_name_helper_handles_missing_names() {
        assert_eq!(file_name_or_default(Path::new("C:/a/b.log"), "x"), "b.log");
        assert_eq!(file_name_or_default(Path::new("C:/"), "fallback"), "fallback");
    }
}
