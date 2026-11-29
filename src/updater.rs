//! Обновления через GitHub Releases.
//!
//! Слой разделён на чистые функции (выбор релиза, ассетов, разбор checksums) и
//! побочные эффекты (сеть, диск, запуск helper-процесса). Чистые функции
//! покрыты тестами без сети; сеть никогда не вызывается из UI-потока.
//!
//! Контракт релиза (см. `docs/RELEASE.md`):
//! - тег `v<semver>`, prerelease выставляется GitHub;
//! - assets: `Actify-rs-<version>-x64-Setup.exe`, `Actify-rs-<version>-win-x64-portable.zip`,
//!   `checksums.txt` в формате `sha256sum` (`<hex>  <file>`);
//! - примечания релиза — только текст: приложение не исполняет команды из них.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tracing::{info, warn};

use crate::version;

/// Лимит скачиваемого обновления (legacy: 512 МБ).
pub const MAX_UPDATE_BYTES: u64 = 512 * 1024 * 1024;
/// Лимит файла checksums.
pub const MAX_CHECKSUM_BYTES: u64 = 1024 * 1024;
/// Лимит текста release notes, который попадает в UI.
pub const MAX_NOTES_CHARS: usize = 8000;
pub const API_TIMEOUT: Duration = Duration::from_secs(20);
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// Имя helper-процесса рядом с основным exe.
pub const HELPER_NAME: &str = "actify-updater.exe";
/// Хосты, с которых разрешено скачивать обновление.
pub const ALLOWED_DOWNLOAD_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
pub const GITHUB_API_ACCEPT: &str = "application/vnd.github+json";
pub const MAX_RELEASES_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("некорректный репозиторий обновлений: {0}")]
    Repository(String),
    #[error("запрос к GitHub не выполнен: {0}")]
    Http(String),
    #[error("GitHub ответил статусом {0}")]
    HttpStatus(u16),
    #[error("некорректный JSON релиза: {0}")]
    Json(String),
    #[error("URL обновления отклонён: {0}")]
    InvalidUrl(String),
    #[error("в релизе нет файла {0}")]
    MissingAsset(&'static str),
    #[error("в релизе нет checksums.txt с SHA-256")]
    MissingChecksums,
    #[error("для файла {0} нет контрольной суммы")]
    MissingChecksum(String),
    #[error("контрольная сумма не совпала: ожидалась {expected}, получена {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("файл обновления больше лимита {limit} байт")]
    TooLarge { limit: u64 },
    #[error("ошибка файловой операции {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("не найден helper обновления {0}")]
    HelperMissing(PathBuf),
    #[error("не удалось запустить helper обновления: {0}")]
    Spawn(String),
}

fn io_error(path: &Path, source: std::io::Error) -> UpdateError {
    UpdateError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Ассет GitHub, нужный для установки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// Найденное обновление.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub html_url: String,
    pub prerelease: bool,
    pub setup: Option<UpdateAsset>,
    pub portable: Option<UpdateAsset>,
    pub checksums: Option<UpdateAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitHubAsset {
    pub name: String,
    #[serde(default)]
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub assets: Vec<GitHubAsset>,
}

/// Проверка обновлений. `Ok(None)` — обновлений нет.
pub fn check_for_updates(
    repository: &str,
    include_beta: bool,
    current_version: &str,
) -> Result<Option<UpdateInfo>, UpdateError> {
    let repository =
        normalize_repository(repository).ok_or_else(|| UpdateError::Repository(repository.to_string()))?;
    let url = format!("https://api.github.com/repos/{repository}/releases?per_page=20");
    let payload = http_get(&url, GITHUB_API_ACCEPT, MAX_RELEASES_BYTES)?;
    let releases: Vec<GitHubRelease> =
        serde_json::from_slice(&payload).map_err(|error| UpdateError::Json(error.to_string()))?;
    Ok(select_release(
        &releases,
        current_version,
        include_beta,
        &repository,
    ))
}

/// Приводит `owner/repo`, URL и `owner/repo.git` к виду `owner/repo`.
pub fn normalize_repository(value: &str) -> Option<String> {
    let mut repository = value.trim().trim_end_matches('/').to_string();
    for prefix in [
        "https://github.com/",
        "http://github.com/",
        "https://www.github.com/",
    ] {
        if let Some(rest) = repository.strip_prefix(prefix) {
            repository = rest.to_string();
            break;
        }
    }
    if let Some(rest) = repository.strip_suffix(".git") {
        repository = rest.to_string();
    }
    let mut parts = repository.split('/');
    let owner = parts.next()?;
    let name = parts.next()?;
    if parts.next().is_some() || owner.is_empty() || name.is_empty() {
        return None;
    }
    let valid = |part: &str| {
        part.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
            && part != "."
            && part != ".."
    };
    (valid(owner) && valid(name)).then(|| format!("{owner}/{name}"))
}

/// Выбирает самый новый подходящий релиз и его ассеты.
pub fn select_release(
    releases: &[GitHubRelease],
    current_version: &str,
    include_beta: bool,
    repository: &str,
) -> Option<UpdateInfo> {
    let mut best: Option<(semver::Version, &GitHubRelease)> = None;
    for release in releases.iter().filter(|release| !release.draft) {
        let Ok(candidate) = version::parse(&release.tag_name) else {
            continue;
        };
        let prerelease = release.prerelease || !candidate.pre.is_empty();
        if prerelease && !include_beta {
            continue;
        }
        if !version::is_newer(&release.tag_name, current_version) {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(best_version, _)| candidate > *best_version)
        {
            best = Some((candidate, release));
        }
    }
    let (candidate, release) = best?;
    let tag = release.tag_name.trim().to_string();
    let html_url = release
        .html_url
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("https://github.com/{repository}/releases/tag/{tag}"));
    Some(UpdateInfo {
        version: candidate.to_string(),
        tag,
        notes: truncate_notes(release.body.as_deref().unwrap_or_default()),
        html_url,
        prerelease: release.prerelease || !candidate.pre.is_empty(),
        setup: pick_asset(&release.assets, AssetKind::Setup),
        portable: pick_asset(&release.assets, AssetKind::Portable),
        checksums: pick_asset(&release.assets, AssetKind::Checksums),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetKind {
    Setup,
    Portable,
    Checksums,
}

fn asset_score(kind: AssetKind, name: &str) -> Option<i32> {
    let lower = name.to_ascii_lowercase();
    match kind {
        AssetKind::Setup => {
            if !lower.ends_with("setup.exe") {
                return None;
            }
            let mut score = 10;
            if lower.contains("x64") || lower.contains("win64") {
                score += 4;
            }
            if lower.contains("actify") {
                score += 2;
            }
            Some(score)
        }
        AssetKind::Portable => {
            if !lower.ends_with("portable.zip") {
                return None;
            }
            let mut score = 10;
            if lower.contains("x64") || lower.contains("win64") {
                score += 4;
            }
            if lower.contains("actify") {
                score += 2;
            }
            Some(score)
        }
        AssetKind::Checksums => {
            if lower == "checksums.txt" {
                Some(20)
            } else if lower.contains("sha256") && lower.ends_with(".txt") {
                Some(10)
            } else {
                None
            }
        }
    }
}

fn pick_asset(assets: &[GitHubAsset], kind: AssetKind) -> Option<UpdateAsset> {
    assets
        .iter()
        .filter(|asset| !asset.browser_download_url.trim().is_empty())
        .filter_map(|asset| asset_score(kind, &asset.name).map(|score| (score, asset)))
        .max_by_key(|(score, _)| *score)
        .map(|(_, asset)| UpdateAsset {
            name: asset.name.clone(),
            url: asset.browser_download_url.clone(),
            size: asset.size,
        })
}

fn truncate_notes(notes: &str) -> String {
    let trimmed = notes.trim();
    let mut result: String = trimmed.chars().take(MAX_NOTES_CHARS).collect();
    if trimmed.chars().count() > MAX_NOTES_CHARS {
        result.push_str("\n…");
    }
    result
}

/// Разбирает `checksums.txt` в формате `sha256sum`: `<hex>  <file>` или `<hex> *<file>`.
pub fn parse_checksums(text: &str) -> HashMap<String, String> {
    let mut result = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        if hash.len() != 64 || !hash.chars().all(|ch| ch.is_ascii_hexdigit()) {
            continue;
        }
        let name = name.trim_start_matches('*');
        let name = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(name)
            .to_ascii_lowercase();
        if !name.is_empty() {
            result.insert(name, hash.to_ascii_lowercase());
        }
    }
    result
}

pub fn expected_checksum(text: &str, asset_name: &str) -> Option<String> {
    let checksums = parse_checksums(text);
    let key = Path::new(asset_name)
        .file_name()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| asset_name.to_ascii_lowercase());
    checksums.get(&key).cloned()
}

/// Разрешены только HTTPS-адреса GitHub: релиз не может увести загрузку на чужой хост.
pub fn is_allowed_download_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" || parsed.port_or_known_default() != Some(443) {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    ALLOWED_DOWNLOAD_HOSTS.contains(&host.as_str()) || host.ends_with(".githubusercontent.com")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOutcome {
    pub sha256: String,
    pub bytes: u64,
}

/// Скачивает файл с лимитом и считает SHA-256 по потоку.
pub fn download(url: &str, dest: &Path, limit: u64) -> Result<DownloadOutcome, UpdateError> {
    if !is_allowed_download_url(url) {
        return Err(UpdateError::InvalidUrl(url.to_string()));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
    }
    let Some(result) = crate::http::block_on(download_async(url, dest, limit)) else {
        return Err(UpdateError::Http("runtime недоступен".to_string()));
    };
    result
}

async fn download_async(url: &str, dest: &Path, limit: u64) -> Result<DownloadOutcome, UpdateError> {
    use futures_util::StreamExt;

    let client = reqwest::Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .connect_timeout(Duration::from_secs(20))
        .user_agent(crate::http::USER_AGENT)
        .build()
        .map_err(|error| UpdateError::Http(error.to_string()))?;
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/octet-stream")
        .send()
        .await
        .map_err(|error| UpdateError::Http(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::HttpStatus(status.as_u16()));
    }
    if response.content_length().is_some_and(|length| length > limit) {
        return Err(UpdateError::TooLarge { limit });
    }
    let mut file = File::create(dest).map_err(|error| io_error(dest, error))?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| UpdateError::Http(error.to_string()))?;
        total += chunk.len() as u64;
        if total > limit {
            drop(file);
            let _ = fs::remove_file(dest);
            return Err(UpdateError::TooLarge { limit });
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|error| io_error(dest, error))?;
    }
    file.flush().map_err(|error| io_error(dest, error))?;
    Ok(DownloadOutcome {
        sha256: hex(hasher.finalize().as_ref()),
        bytes: total,
    })
}

/// Пересчитывает SHA-256 файла (helper делает это ещё раз перед установкой).
pub fn verify_file_sha256(path: &Path, expected: &str) -> Result<(), UpdateError> {
    let mut file = File::open(path).map_err(|error| io_error(path, error))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| io_error(path, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = hex(hasher.finalize().as_ref());
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(UpdateError::ChecksumMismatch {
            expected: expected.to_ascii_lowercase(),
            actual,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(result, "{byte:02x}");
    }
    result
}

fn http_get(url: &str, accept: &str, limit: u64) -> Result<Vec<u8>, UpdateError> {
    let Some(result) = crate::http::block_on(async {
        let client = reqwest::Client::builder()
            .timeout(API_TIMEOUT)
            .user_agent(crate::http::USER_AGENT)
            .build()
            .map_err(|error| UpdateError::Http(error.to_string()))?;
        let response = client
            .get(url)
            .header(reqwest::header::ACCEPT, accept)
            .send()
            .await
            .map_err(|error| UpdateError::Http(error.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(UpdateError::HttpStatus(status.as_u16()));
        }
        if response.content_length().is_some_and(|length| length > limit) {
            return Err(UpdateError::TooLarge { limit });
        }
        let body = response
            .bytes()
            .await
            .map_err(|error| UpdateError::Http(error.to_string()))?;
        if body.len() as u64 > limit {
            return Err(UpdateError::TooLarge { limit });
        }
        Ok(body.to_vec())
    }) else {
        return Err(UpdateError::Http("runtime недоступен".to_string()));
    };
    result
}

/// Способ установки: NSIS-установщик или замена файла portable-сборки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    Installed,
    Portable,
}

impl InstallMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Portable => "portable",
        }
    }
}

/// Чистая часть определения режима (тестируется без реестра).
pub fn detect_mode_with(portable_env: Option<&str>, installed_marker: bool) -> InstallMode {
    if portable_env.is_some_and(|value| !value.trim().is_empty()) {
        InstallMode::Portable
    } else if installed_marker {
        InstallMode::Installed
    } else {
        InstallMode::Portable
    }
}

/// Portable определяется по `PORTABLE_EXECUTABLE_FILE`, установленная — по uninstall.exe/ключу.
pub fn detect_mode(current_exe: &Path) -> InstallMode {
    let portable = std::env::var("PORTABLE_EXECUTABLE_FILE").ok();
    detect_mode_with(portable.as_deref(), installed_marker(current_exe))
}

fn installed_marker(current_exe: &Path) -> bool {
    let uninstaller_present = current_exe
        .parent()
        .is_some_and(|directory| directory.join("uninstall.exe").is_file());
    uninstaller_present || uninstall_key_exists()
}

#[cfg(windows)]
fn uninstall_key_exists() -> bool {
    use ::windows::Win32::Foundation::ERROR_SUCCESS;
    use ::windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, RegCloseKey, RegOpenKeyExW,
    };
    use ::windows::core::HSTRING;

    let path = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Actify-rs");
    let mut key = HKEY::default();
    let result = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_QUERY_VALUE, &mut key) };
    if result == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(key);
        }
        true
    } else {
        false
    }
}

#[cfg(not(windows))]
fn uninstall_key_exists() -> bool {
    false
}

/// План установки: что скачано, куда ставить и с какими аргументами перезапускать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    pub mode: InstallMode,
    pub version: String,
    pub asset_path: PathBuf,
    pub asset_name: String,
    pub target_exe: PathBuf,
    pub restart_args: Vec<String>,
    pub workdir: PathBuf,
    pub sha256: String,
    pub helper: PathBuf,
    pub log_file: PathBuf,
}

pub struct PrepareOptions<'a> {
    pub current_exe: &'a Path,
    pub temp_root: &'a Path,
    pub log_file: &'a Path,
    pub helper: Option<&'a Path>,
    pub restart_hidden: bool,
}

/// Скачивает нужный ассет, проверяет SHA-256 и собирает план для helper-процесса.
pub fn prepare_update(info: &UpdateInfo, options: PrepareOptions<'_>) -> Result<InstallPlan, UpdateError> {
    let mode = detect_mode(options.current_exe);
    let asset = match mode {
        InstallMode::Installed => info.setup.clone().ok_or(UpdateError::MissingAsset("Setup.exe"))?,
        InstallMode::Portable => info
            .portable
            .clone()
            .ok_or(UpdateError::MissingAsset("portable.zip"))?,
    };
    let checksums = info.checksums.clone().ok_or(UpdateError::MissingChecksums)?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let workdir = options.temp_root.join(format!(
        "Actify-update-{}-{}-{stamp}",
        sanitize_component(&info.version),
        std::process::id()
    ));
    fs::create_dir_all(&workdir).map_err(|error| io_error(&workdir, error))?;

    let result = (|| {
        let checksum_path = workdir.join("checksums.txt");
        download(&checksums.url, &checksum_path, MAX_CHECKSUM_BYTES)?;
        let text = fs::read_to_string(&checksum_path).map_err(|error| io_error(&checksum_path, error))?;
        let expected = expected_checksum(&text, &asset.name)
            .ok_or_else(|| UpdateError::MissingChecksum(asset.name.clone()))?;

        let file_name =
            asset_file_name(&asset.name).ok_or_else(|| UpdateError::InvalidUrl(asset.name.clone()))?;
        let asset_path = workdir.join(&file_name);
        let outcome = download(&asset.url, &asset_path, MAX_UPDATE_BYTES)?;
        if !outcome.sha256.eq_ignore_ascii_case(&expected) {
            return Err(UpdateError::ChecksumMismatch {
                expected: expected.to_ascii_lowercase(),
                actual: outcome.sha256,
            });
        }

        let helper = options.helper.map(Path::to_path_buf).unwrap_or_else(|| {
            options
                .current_exe
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(HELPER_NAME)
        });
        if !helper.is_file() {
            return Err(UpdateError::HelperMissing(helper));
        }
        Ok(InstallPlan {
            mode,
            version: info.version.clone(),
            asset_path,
            asset_name: file_name,
            target_exe: options.current_exe.to_path_buf(),
            restart_args: if options.restart_hidden {
                vec!["--hidden".to_string()]
            } else {
                Vec::new()
            },
            workdir: workdir.clone(),
            sha256: expected.to_ascii_lowercase(),
            helper,
            log_file: options.log_file.to_path_buf(),
        })
    })();

    if result.is_err() {
        let _ = fs::remove_dir_all(&workdir);
    }
    result
}

fn sanitize_component(value: &str) -> String {
    let sanitized: String = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "unknown".to_string()
    } else {
        sanitized
    }
}

/// Оставляет только имя файла: релиз не может записать что-то вне workdir.
pub fn asset_file_name(value: &str) -> Option<String> {
    let name = Path::new(value).file_name()?.to_string_lossy().to_string();
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') {
        return None;
    }
    Some(name)
}

/// Запускает helper, который дождётся выхода приложения и заменит файлы.
pub fn spawn_helper(plan: &InstallPlan) -> Result<(), UpdateError> {
    if !plan.helper.is_file() {
        return Err(UpdateError::HelperMissing(plan.helper.clone()));
    }
    if !plan.asset_path.is_file() {
        return Err(UpdateError::Io {
            path: plan.asset_path.clone(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "ассет обновления отсутствует"),
        });
    }
    let mut command = Command::new(&plan.helper);
    command
        .arg("--pid")
        .arg(std::process::id().to_string())
        .arg("--mode")
        .arg(plan.mode.as_str())
        .arg("--asset")
        .arg(&plan.asset_path)
        .arg("--target")
        .arg(&plan.target_exe)
        .arg("--workdir")
        .arg(&plan.workdir)
        .arg("--sha256")
        .arg(&plan.sha256)
        .arg("--log")
        .arg(&plan.log_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for argument in &plan.restart_args {
        command.arg("--restart-arg").arg(argument);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    command.spawn().map_err(|error| {
        warn!(stage = "update.helper_spawn_failed", error = %error);
        UpdateError::Spawn(error.to_string())
    })?;
    info!(
        stage = "update.helper_started",
        version = %plan.version,
        mode = plan.mode.as_str(),
        workdir = %plan.workdir.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, url: &str) -> GitHubAsset {
        GitHubAsset {
            name: name.to_string(),
            browser_download_url: url.to_string(),
            size: 1024,
        }
    }

    fn release(tag: &str, prerelease: bool, assets: Vec<GitHubAsset>) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.to_string(),
            body: Some(format!("Notes for {tag}")),
            draft: false,
            prerelease,
            html_url: Some(format!("https://github.com/peshk0v/Actify-rs/releases/tag/{tag}")),
            assets,
        }
    }

    fn release_assets(version: &str) -> Vec<GitHubAsset> {
        vec![
            asset(
                &format!("Actify-rs-{version}-x64-Setup.exe"),
                "https://github.com/peshk0v/Actify-rs/releases/download/v0.2.0/setup.exe",
            ),
            asset(
                &format!("Actify-rs-{version}-win-x64-portable.zip"),
                "https://github.com/peshk0v/Actify-rs/releases/download/v0.2.0/portable.zip",
            ),
            asset(
                "checksums.txt",
                "https://github.com/peshk0v/Actify-rs/releases/download/v0.2.0/checksums.txt",
            ),
        ]
    }

    #[test]
    fn repository_input_is_normalized() {
        assert_eq!(
            normalize_repository("peshk0v/Actify-rs").as_deref(),
            Some("peshk0v/Actify-rs")
        );
        assert_eq!(
            normalize_repository("https://github.com/peshk0v/Actify-rs/").as_deref(),
            Some("peshk0v/Actify-rs")
        );
        assert_eq!(
            normalize_repository("https://github.com/peshk0v/Actify-rs.git").as_deref(),
            Some("peshk0v/Actify-rs")
        );
        assert!(normalize_repository("").is_none());
        assert!(normalize_repository("owner").is_none());
        assert!(normalize_repository("owner/repo/extra").is_none());
        assert!(normalize_repository("../etc/passwd").is_none());
        assert!(normalize_repository("owner/re po").is_none());
    }

    #[test]
    fn stable_channel_ignores_beta_and_current_release() {
        let releases = vec![
            release("v0.2.0", false, release_assets("0.2.0")),
            release("v0.3.0-beta.1", true, release_assets("0.3.0-beta.1")),
            release("v0.1.0", false, Vec::new()),
        ];
        let selected = select_release(&releases, "0.1.0", false, "peshk0v/Actify-rs").expect("stable update");
        assert_eq!(selected.version, "0.2.0");
        assert!(!selected.prerelease);
        assert!(select_release(&releases, "0.2.0", false, "peshk0v/Actify-rs").is_none());
    }

    #[test]
    fn beta_channel_picks_prerelease_and_assets() {
        let releases = vec![
            release("v0.2.0", false, release_assets("0.2.0")),
            release("v0.3.0-beta.1", true, release_assets("0.3.0-beta.1")),
        ];
        let selected = select_release(&releases, "0.2.0", true, "peshk0v/Actify-rs").expect("beta update");
        assert_eq!(selected.version, "0.3.0-beta.1");
        assert!(selected.prerelease);
        assert_eq!(
            selected.setup.as_ref().map(|asset| asset.name.as_str()),
            Some("Actify-rs-0.3.0-beta.1-x64-Setup.exe")
        );
        assert_eq!(
            selected.portable.as_ref().map(|asset| asset.name.as_str()),
            Some("Actify-rs-0.3.0-beta.1-win-x64-portable.zip")
        );
        assert_eq!(
            selected.checksums.as_ref().map(|asset| asset.name.as_str()),
            Some("checksums.txt")
        );
        assert!(selected.notes.contains("0.3.0-beta.1"));
    }

    #[test]
    fn drafts_and_invalid_tags_are_skipped() {
        let mut draft = release("v9.9.9", false, release_assets("9.9.9"));
        draft.draft = true;
        let releases = vec![
            draft,
            release("not-a-version", false, Vec::new()),
            release("v0.2.0", false, release_assets("0.2.0")),
        ];
        let selected = select_release(&releases, "0.1.0", false, "peshk0v/Actify-rs").expect("release");
        assert_eq!(selected.version, "0.2.0");
    }

    #[test]
    fn checksums_are_parsed_in_sha256sum_format() {
        let text = "\
# comment
ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789  dist/Actify-rs-0.2.0-x64-Setup.exe
1111111111111111111111111111111111111111111111111111111111111111 *portable.zip
bad  ignored.txt
2222222222222222222222222222222222222222222222222222222222222222
";
        let checksums = parse_checksums(text);
        assert_eq!(
            checksums.get("actify-rs-0.2.0-x64-setup.exe").map(String::as_str),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(
            expected_checksum(text, "portable.zip").as_deref(),
            Some("1111111111111111111111111111111111111111111111111111111111111111")
        );
        assert!(expected_checksum(text, "missing.zip").is_none());
        assert_eq!(checksums.len(), 2);
    }

    #[test]
    fn only_https_github_hosts_are_allowed() {
        assert!(is_allowed_download_url(
            "https://github.com/peshk0v/Actify-rs/releases/download/v0.2.0/setup.exe"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/x"
        ));
        assert!(is_allowed_download_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/x"
        ));
        assert!(!is_allowed_download_url("http://github.com/x"));
        assert!(!is_allowed_download_url("https://evil.example.com/setup.exe"));
        assert!(!is_allowed_download_url(
            "https://github.com.evil.example/setup.exe"
        ));
        assert!(!is_allowed_download_url("file:///C:/setup.exe"));
    }

    #[test]
    fn install_mode_prefers_portable_env() {
        assert_eq!(
            detect_mode_with(Some(r"C:\portable\actify-rs.exe"), true),
            InstallMode::Portable
        );
        assert_eq!(detect_mode_with(None, true), InstallMode::Installed);
        assert_eq!(detect_mode_with(Some("  "), false), InstallMode::Portable);
        assert_eq!(detect_mode_with(None, false), InstallMode::Portable);
    }

    #[test]
    fn asset_names_cannot_escape_the_work_directory() {
        assert_eq!(
            asset_file_name("Actify-rs-0.2.0-x64-Setup.exe").as_deref(),
            Some("Actify-rs-0.2.0-x64-Setup.exe")
        );
        assert_eq!(
            asset_file_name(r"..\..\Windows\System32\evil.exe").as_deref(),
            Some("evil.exe")
        );
        assert_eq!(
            asset_file_name("../portable.zip").as_deref(),
            Some("portable.zip")
        );
        assert!(asset_file_name("..").is_none());
        assert!(asset_file_name("").is_none());
    }

    #[test]
    fn notes_are_truncated_for_the_ui() {
        let long = "a".repeat(MAX_NOTES_CHARS + 10);
        let notes = truncate_notes(&long);
        assert!(notes.ends_with('…'));
        assert_eq!(notes.chars().count(), MAX_NOTES_CHARS + 2);
        assert_eq!(truncate_notes("  hi  "), "hi");
    }

    #[test]
    fn release_json_fixture_is_parsed() {
        let json = r#"[
            {
                "tag_name": "v0.2.0",
                "body": "Notes",
                "draft": false,
                "prerelease": false,
                "html_url": "https://github.com/peshk0v/Actify-rs/releases/tag/v0.2.0",
                "assets": [
                    {"name": "Actify-rs-0.2.0-x64-Setup.exe", "browser_download_url": "https://github.com/a", "size": 1},
                    {"name": "Actify-rs-0.2.0-win-x64-portable.zip", "browser_download_url": "https://github.com/b", "size": 2},
                    {"name": "checksums.txt", "browser_download_url": "https://github.com/c", "size": 3}
                ]
            }
        ]"#;
        let releases: Vec<GitHubRelease> = serde_json::from_str(json).expect("fixture");
        let info = select_release(&releases, "0.1.0", false, "peshk0v/Actify-rs").expect("update");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.setup.expect("setup").size, 1);
        assert_eq!(info.portable.expect("portable").size, 2);
        assert_eq!(info.checksums.expect("checksums").size, 3);
    }
}
