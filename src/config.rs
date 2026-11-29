use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::consts::{APP_VERSION, DEFAULT_UPDATE_REPOSITORY};
use crate::model::Track;
use crate::platform::Platform;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub schema_version: u32,
    pub platforms_enabled: BTreeMap<String, bool>,
    pub show_listen_button: bool,
    pub show_watch_button: bool,
    pub show_paused_track: bool,
    pub share_actify: bool,
    pub minimize_to_tray: bool,
    pub launch_at_startup: bool,
    pub launch_in_tray_at_startup: bool,
    pub auto_check_updates: bool,
    pub include_beta_updates: bool,
    pub acrylic_backdrop: bool,
    pub update_repository: String,
    pub language: Option<String>,
    pub blocked_domains: Vec<String>,
    pub hidden_activities: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            platforms_enabled: BTreeMap::new(),
            show_listen_button: true,
            show_watch_button: true,
            show_paused_track: false,
            share_actify: true,
            minimize_to_tray: true,
            launch_at_startup: false,
            launch_in_tray_at_startup: false,
            auto_check_updates: true,
            include_beta_updates: APP_VERSION.contains("-beta"),
            acrylic_backdrop: false,
            update_repository: DEFAULT_UPDATE_REPOSITORY.to_string(),
            language: None,
            blocked_domains: Vec::new(),
            hidden_activities: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigOrigin {
    Defaults,
    File,
    RecoveredCorrupt,
    MigratedLegacy,
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: Config,
    pub origin: ConfigOrigin,
    pub path: PathBuf,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("не удалось прочитать конфиг {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("не удалось записать конфиг {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("некорректный JSON конфига: {0}")]
    Json(#[from] serde_json::Error),
    #[error("у конфига нет родительского каталога: {0}")]
    InvalidPath(PathBuf),
}

impl Config {
    pub fn is_platform_enabled(&self, platform: Platform) -> bool {
        self.platforms_enabled
            .get(platform.key())
            .is_none_or(|enabled| *enabled)
    }

    pub fn set_platform_enabled(&mut self, platform: Platform, enabled: bool) {
        self.platforms_enabled.insert(platform.key().to_string(), enabled);
    }

    pub fn disabled_platforms(&self) -> Vec<Platform> {
        self.platforms_enabled
            .iter()
            .filter(|(_, enabled)| !**enabled)
            .filter_map(|(key, _)| Platform::from_key(key))
            .collect()
    }

    pub fn domain_blocked(&self, site: Option<&str>) -> bool {
        domain_matches(site, &self.blocked_domains)
    }

    /// Скрыта ли активность: точный ключ `platform\0title\0artist` или домен трека.
    ///
    /// Домен берётся из `site`, а если мост его не заполнил — из `source_url`,
    /// иначе блокировка `music.yandex.ru` не сработает для части браузерных сессий.
    pub fn is_hidden(&self, track: &Track) -> bool {
        let key = track.activity_key();
        self.hidden_activities.iter().any(|entry| entry == &key)
            || self.domain_blocked(track_domain(track).as_deref())
    }

    pub fn normalize(&mut self) {
        if self.schema_version == 0 {
            self.schema_version = SCHEMA_VERSION;
        }
        self.platforms_enabled = normalize_platform_map(std::mem::take(&mut self.platforms_enabled));
        self.blocked_domains = normalize_domains(std::mem::take(&mut self.blocked_domains));
        self.hidden_activities = normalize_hidden_activities(std::mem::take(&mut self.hidden_activities));
        if self.update_repository.trim().is_empty() {
            self.update_repository = DEFAULT_UPDATE_REPOSITORY.to_string();
        } else {
            self.update_repository = normalize_update_repository(&self.update_repository);
        }
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), ConfigError> {
        let parent = path
            .parent()
            .ok_or_else(|| ConfigError::InvalidPath(path.to_path_buf()))?;
        fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
            path: parent.to_path_buf(),
            source,
        })?;
        let mut payload = serde_json::to_vec_pretty(self)?;
        payload.push(b'\n');
        let file_name = path
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| "config.json".to_string());
        let temporary = parent.join(format!(".{file_name}.tmp"));
        let mut file = fs::File::create(&temporary).map_err(|source| ConfigError::Write {
            path: temporary.clone(),
            source,
        })?;
        file.write_all(&payload).map_err(|source| ConfigError::Write {
            path: temporary.clone(),
            source,
        })?;
        file.sync_all().map_err(|source| ConfigError::Write {
            path: temporary.clone(),
            source,
        })?;
        drop(file);
        fs::rename(&temporary, path).map_err(|source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        })
    }
}

pub fn load_from(path: &Path) -> Result<LoadedConfig, ConfigError> {
    let payload = match fs::read(path) {
        Ok(value) => value,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(LoadedConfig {
                config: Config::default(),
                origin: ConfigOrigin::Defaults,
                path: path.to_path_buf(),
            });
        }
        Err(source) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    match serde_json::from_slice::<Config>(&payload) {
        Ok(mut config) => {
            config.normalize();
            Ok(LoadedConfig {
                config,
                origin: ConfigOrigin::File,
                path: path.to_path_buf(),
            })
        }
        Err(_) => {
            let backup = path.with_extension("json.corrupt");
            let _ = fs::rename(path, &backup);
            Ok(LoadedConfig {
                config: Config::default(),
                origin: ConfigOrigin::RecoveredCorrupt,
                path: path.to_path_buf(),
            })
        }
    }
}

pub fn load_effective(primary: &Path, legacy: &Path) -> Result<LoadedConfig, ConfigError> {
    if primary.exists() {
        return load_from(primary);
    }
    let mut loaded = load_from(legacy)?;
    if loaded.origin == ConfigOrigin::File {
        loaded.origin = ConfigOrigin::MigratedLegacy;
    }
    loaded.path = primary.to_path_buf();
    Ok(loaded)
}
/// Приводит `updateRepository` к `owner/repo`; старый дефолт оригинала
/// (`goshkow/Actify`) мигрирует на форк, иначе приложение обновлялось бы чужой сборкой.
pub fn normalize_update_repository(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(crate::consts::LEGACY_UPDATE_REPOSITORY) {
        return DEFAULT_UPDATE_REPOSITORY.to_string();
    }
    crate::updater::normalize_repository(trimmed).unwrap_or_else(|| DEFAULT_UPDATE_REPOSITORY.to_string())
}

fn normalize_platform_map(source: BTreeMap<String, bool>) -> BTreeMap<String, bool> {
    let mut normalized = BTreeMap::new();
    for (key, enabled) in source {
        if let Some(platform) = Platform::from_key(&key).or_else(|| Platform::from_legacy_name(&key)) {
            normalized.insert(platform.key().to_string(), enabled);
        }
    }
    normalized
}

/// Ключ скрытой активности: ровно три непустые части, разделённые NUL.
fn normalize_hidden_activities(values: Vec<String>) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for value in values {
        let key = value.trim_matches('\u{0}').trim().to_string();
        let parts: Vec<&str> = key.split('\u{0}').collect();
        if parts.len() != 3 || parts.iter().any(|part| part.trim().is_empty()) {
            continue;
        }
        if !result.contains(&key) {
            result.push(key);
        }
    }
    result
}

pub fn normalize_domain(value: &str) -> Option<String> {
    let mut candidate = value.trim().to_lowercase();
    if candidate.is_empty() {
        return None;
    }
    // Пользователь может вставить `*.example.com`, полный URL или `example.com/path`.
    while let Some(rest) = candidate.strip_prefix("*.") {
        candidate = rest.to_string();
    }
    let with_scheme = if candidate.contains("://") {
        candidate.clone()
    } else {
        format!("https://{candidate}")
    };
    let url = url::Url::parse(&with_scheme).ok()?;
    let host = url.host_str()?.trim_end_matches('.').to_lowercase();
    if host.is_empty() {
        return None;
    }
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Some(host);
    }
    // Домен без точки (`localhost`, мусор) блокировать опасно: он совпадёт слишком широко.
    host.contains('.').then_some(host)
}

/// Нормализованный домен трека: `site`, иначе хост `source_url`.
pub fn track_domain(track: &Track) -> Option<String> {
    if let Some(domain) = track.site.as_deref().and_then(normalize_domain) {
        return Some(domain);
    }
    let source = track.source_url.as_deref()?;
    let url = url::Url::parse(source).ok()?;
    let host = url.host_str()?.trim_end_matches('.').to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    (!host.is_empty()).then_some(host)
}

pub fn normalize_domains(values: Vec<String>) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for value in values {
        if let Some(domain) = normalize_domain(&value)
            && !result.contains(&domain)
        {
            result.push(domain);
        }
    }
    result
}

/// Матчинг домена: `site == domain || site.ends_with("." + domain)`.
pub fn domain_matches(site: Option<&str>, blocked_domains: &[String]) -> bool {
    let Some(site) = site else {
        return false;
    };
    let Some(value) = normalize_domain(site) else {
        return false;
    };
    blocked_domains.iter().any(|domain| {
        let domain = domain.as_str();
        value == domain || value.ends_with(&format!(".{domain}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Platform;

    fn sample_track(platform: Platform, title: &str, artist: &str, site: Option<&str>) -> Track {
        Track {
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            platform,
            kind: platform.kind(),
            source: "Chrome".to_string(),
            source_group: None,
            session_key: "session".to_string(),
            source_url: None,
            site: site.map(|value| value.to_string()),
            source_context: None,
            artwork_url: None,
            position_ms: 0,
            duration_ms: 0,
            paused: false,
            foreground: false,
            live: false,
        }
    }

    #[test]
    fn defaults_match_legacy_configuration() {
        let config = Config::default();
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        assert!(config.platforms_enabled.is_empty());
        assert!(config.show_listen_button);
        assert!(config.show_watch_button);
        assert!(!config.show_paused_track);
        assert!(config.share_actify);
        assert!(config.minimize_to_tray);
        assert!(!config.launch_at_startup);
        assert!(!config.launch_in_tray_at_startup);
        assert!(config.auto_check_updates);
        assert_eq!(
            config.include_beta_updates,
            APP_VERSION.contains("-beta"),
            "beta builds opt into beta updates by default, stable builds do not"
        );
        assert!(!config.acrylic_backdrop);
        assert_eq!(config.update_repository, "peshk0v/Actify-rs");
        assert_eq!(config.language, None);
        assert!(config.blocked_domains.is_empty());
        assert!(config.hidden_activities.is_empty());
    }

    #[test]
    fn config_serializes_with_legacy_camel_case_keys() {
        let json = serde_json::to_value(Config::default()).expect("serialize");
        let object = json.as_object().expect("object");
        for key in [
            "schemaVersion",
            "platformsEnabled",
            "showListenButton",
            "showWatchButton",
            "showPausedTrack",
            "shareActify",
            "minimizeToTray",
            "launchAtStartup",
            "launchInTrayAtStartup",
            "autoCheckUpdates",
            "includeBetaUpdates",
            "acrylicBackdrop",
            "updateRepository",
            "language",
            "blockedDomains",
            "hiddenActivities",
        ] {
            assert!(object.contains_key(key), "missing {key}");
        }
    }

    #[test]
    fn legacy_config_with_unknown_and_missing_fields_is_accepted() {
        let json = r#"{
            "platformsEnabled": {"Яндекс Музыка": false, "youtube-video": false},
            "showPausedTrack": true,
            "blockedDomains": ["https://WWW.Example.COM/path"],
            "futureField": 42
        }"#;
        let mut config: Config = serde_json::from_str(json).expect("deserialize");
        config.normalize();
        assert!(config.show_paused_track);
        assert!(config.show_listen_button);
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        assert!(!config.is_platform_enabled(Platform::Yandex));
        assert!(!config.is_platform_enabled(Platform::YouTube));
        assert!(config.is_platform_enabled(Platform::Spotify));
        assert_eq!(config.blocked_domains, vec!["example.com".to_string()]);
        assert!(config.platforms_enabled.contains_key("yandex"));
    }

    #[test]
    fn domains_are_normalized_and_deduplicated() {
        let normalized = normalize_domains(vec![
            " https://WWW.Example.com/watch?x=1 ".to_string(),
            "example.com".to_string(),
            "http://sub.example.com/".to_string(),
            "localhost".to_string(),
            "".to_string(),
        ]);
        assert_eq!(
            normalized,
            vec!["example.com".to_string(), "sub.example.com".to_string()]
        );
    }

    #[test]
    fn blocked_domain_matches_subdomains_only() {
        let domains = vec!["example.com".to_string()];
        assert!(domain_matches(Some("example.com"), &domains));
        assert!(domain_matches(Some("www.example.com"), &domains));
        assert!(domain_matches(Some("music.example.com"), &domains));
        assert!(!domain_matches(Some("notexample.com"), &domains));
        assert!(!domain_matches(Some("example.com.evil.net"), &domains));
        assert!(!domain_matches(None, &domains));
    }

    #[test]
    fn domain_matching_accepts_urls_ports_and_wildcards() {
        let domains = normalize_domains(vec![
            "*.Example.COM".to_string(),
            "https://www.kinopoisk.ru:443/films/1".to_string(),
        ]);
        assert_eq!(
            domains,
            vec!["example.com".to_string(), "kinopoisk.ru".to_string()]
        );
        assert!(domain_matches(
            Some("https://music.example.com/watch?v=1"),
            &domains
        ));
        assert!(domain_matches(Some("KINOPOISK.RU"), &domains));
        assert!(!domain_matches(Some("www.example.org"), &domains));
    }

    #[test]
    fn hidden_domain_falls_back_to_source_url_host() {
        let config = Config {
            blocked_domains: vec!["kinopoisk.ru".to_string()],
            ..Config::default()
        };
        let mut track = sample_track(Platform::Kinopoisk, "Film", "Studio", None);
        track.source_url = Some("https://www.kinopoisk.ru/film/1/".to_string());
        assert!(config.is_hidden(&track));
        track.source_url = Some("https://example.com/film/1/".to_string());
        assert!(!config.is_hidden(&track));
    }

    #[test]
    fn hidden_activity_uses_platform_title_artist_key() {
        let mut config = Config::default();
        let track = sample_track(Platform::Spotify, "Song", "Artist", None);
        assert!(!config.is_hidden(&track));
        config.hidden_activities.push(track.activity_key());
        assert!(config.is_hidden(&track));
        let blocked_by_site = sample_track(Platform::Yandex, "Song", "Artist", Some("music.yandex.ru"));
        config.blocked_domains = vec!["yandex.ru".to_string()];
        assert!(config.is_hidden(&blocked_by_site));
    }

    #[test]
    fn legacy_update_repository_migrates_to_the_fork() {
        assert_eq!(normalize_update_repository("goshkow/Actify"), "peshk0v/Actify-rs");
        assert_eq!(
            normalize_update_repository("https://github.com/peshk0v/Actify-rs"),
            "peshk0v/Actify-rs"
        );
        assert_eq!(normalize_update_repository("someone/other"), "someone/other");
        assert_eq!(normalize_update_repository("not a repo"), "peshk0v/Actify-rs");
    }

    #[test]
    fn atomic_save_and_load_roundtrip() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("config.json");
        let mut config = Config {
            show_paused_track: true,
            blocked_domains: vec!["https://www.example.com/".to_string()],
            ..Config::default()
        };
        config.set_platform_enabled(Platform::Kick, false);
        config.save_atomic(&path).expect("save");
        let loaded = load_from(&path).expect("load");
        assert_eq!(loaded.origin, ConfigOrigin::File);
        assert!(loaded.config.show_paused_track);
        assert!(!loaded.config.is_platform_enabled(Platform::Kick));
        assert_eq!(loaded.config.blocked_domains, vec!["example.com".to_string()]);
        assert!(!directory.path().join(".config.json.tmp").exists());
    }

    #[test]
    fn missing_file_yields_defaults() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("config.json");
        let loaded = load_from(&path).expect("load");
        assert_eq!(loaded.origin, ConfigOrigin::Defaults);
        assert_eq!(loaded.config, Config::default());
    }

    #[test]
    fn corrupt_file_is_backed_up_and_replaced_with_defaults() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("config.json");
        fs::write(&path, b"{ not json").expect("write");
        let loaded = load_from(&path).expect("load");
        assert_eq!(loaded.origin, ConfigOrigin::RecoveredCorrupt);
        assert_eq!(loaded.config, Config::default());
        assert!(directory.path().join("config.json.corrupt").exists());
        assert!(!path.exists());
    }

    #[test]
    fn legacy_file_is_migrated_to_primary_path() {
        let directory = tempfile::tempdir().expect("temp dir");
        let legacy = directory.path().join("legacy.json");
        let primary = directory.path().join("config.json");
        fs::write(&legacy, br#"{"showWatchButton": false}"#).expect("write");
        let loaded = load_effective(&primary, &legacy).expect("load");
        assert_eq!(loaded.origin, ConfigOrigin::MigratedLegacy);
        assert!(!loaded.config.show_watch_button);
        assert_eq!(loaded.path, primary);
    }
}
