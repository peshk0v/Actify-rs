// Actify-rs updater helper: ждёт завершения приложения и заменяет файлы.
//
// Отдельный процесс нужен потому, что Windows не даёт перезаписать запущенный
// exe. Helper не исполняет команды из release notes, не ходит в сеть и работает
// только с путями, которые передал основной процесс.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 512;
const DEFAULT_WAIT_SECONDS: u64 = 120;
const COPY_ATTEMPTS: usize = 40;
const COPY_DELAY: Duration = Duration::from_millis(250);

const EXIT_USAGE: i32 = 2;
const EXIT_CHECKSUM: i32 = 3;
const EXIT_WAIT: i32 = 4;
const EXIT_INSTALL: i32 = 5;
const EXIT_EXTRACT: i32 = 6;
const EXIT_RESTART: i32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Installed,
    Portable,
}

#[derive(Debug, Clone)]
struct Options {
    pid: u32,
    mode: Mode,
    asset: PathBuf,
    target: PathBuf,
    workdir: PathBuf,
    sha256: String,
    log: PathBuf,
    restart_args: Vec<String>,
    wait_seconds: u64,
}

fn main() {
    let code = match run(std::env::args().skip(1)) {
        Ok(()) => 0,
        Err(error) => {
            let code = error.code;
            error.log.message(&error.text);
            code
        }
    };
    std::process::exit(code);
}

struct RunError {
    code: i32,
    text: String,
    log: Logger,
}

impl RunError {
    fn new(code: i32, text: impl Into<String>, log: &Logger) -> Self {
        Self {
            code,
            text: text.into(),
            log: log.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct Logger {
    path: PathBuf,
}

impl Logger {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn message(&self, text: &str) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = writeln!(file, "[{stamp}] {text}");
        }
    }
}

fn run<I, S>(args: I) -> Result<(), RunError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = args.into_iter().map(Into::into).collect();
    let log_path = parse_value(&raw, "--log")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("actify-updater.log"));
    let log = Logger::new(log_path);
    let options = match parse_options(&raw) {
        Ok(options) => options,
        Err(message) => return Err(RunError::new(EXIT_USAGE, message, &log)),
    };
    let log = Logger::new(options.log.clone());
    log.message(&format!(
        "start pid={} mode={:?} asset={} target={}",
        options.pid,
        options.mode,
        options.asset.display(),
        options.target.display()
    ));

    if !options.asset.is_file() {
        return Err(RunError::new(
            EXIT_USAGE,
            format!("ассет не найден: {}", options.asset.display()),
            &log,
        ));
    }
    verify_sha256(&options.asset, &options.sha256)
        .map_err(|message| RunError::new(EXIT_CHECKSUM, message, &log))?;
    log.message("checksum ok");

    if !wait_for_exit(options.pid, options.wait_seconds) {
        return Err(RunError::new(
            EXIT_WAIT,
            format!("приложение PID {} не завершилось", options.pid),
            &log,
        ));
    }
    log.message("parent exited");

    match options.mode {
        Mode::Installed => {
            install_installer(&options.asset, &options.target, &log)?;
        }
        Mode::Portable => {
            install_portable(&options, &log)?;
        }
    }

    if options.target.is_file() {
        restart(&options, &log)?;
    } else {
        return Err(RunError::new(
            EXIT_RESTART,
            format!("после установки нет {}", options.target.display()),
            &log,
        ));
    }

    cleanup(&options.workdir, &log);
    log.message("done");
    Ok(())
}

fn parse_options(raw: &[String]) -> Result<Options, String> {
    let pid = parse_value(raw, "--pid")
        .ok_or("не указан --pid")?
        .parse::<u32>()
        .map_err(|_| "некорректный --pid")?;
    if pid == 0 {
        return Err("некорректный --pid".to_string());
    }
    let mode = match parse_value(raw, "--mode").as_deref() {
        Some("installed") => Mode::Installed,
        Some("portable") => Mode::Portable,
        _ => return Err("некорректный --mode".to_string()),
    };
    let asset = absolute("--asset", parse_value(raw, "--asset").ok_or("не указан --asset")?)?;
    let target = absolute(
        "--target",
        parse_value(raw, "--target").ok_or("не указан --target")?,
    )?;
    let workdir = absolute(
        "--workdir",
        parse_value(raw, "--workdir").ok_or("не указан --workdir")?,
    )?;
    let sha256 = parse_value(raw, "--sha256").ok_or("не указан --sha256")?;
    if sha256.len() != 64 || !sha256.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("некорректный --sha256".to_string());
    }
    let log = absolute("--log", parse_value(raw, "--log").ok_or("не указан --log")?)?;
    let wait_seconds = parse_value(raw, "--wait-seconds")
        .map(|value| value.parse::<u64>().unwrap_or(DEFAULT_WAIT_SECONDS))
        .unwrap_or(DEFAULT_WAIT_SECONDS)
        .clamp(1, 900);

    let mut restart_args = Vec::new();
    for pair in raw.windows(2) {
        if pair[0] == "--restart-arg" {
            // Приложению разрешён только флаг скрытого старта.
            if pair[1] != "--hidden" {
                return Err(format!("недопустимый --restart-arg: {}", pair[1]));
            }
            restart_args.push(pair[1].clone());
        }
    }

    Ok(Options {
        pid,
        mode,
        asset,
        target,
        workdir,
        sha256: sha256.to_ascii_lowercase(),
        log,
        restart_args,
        wait_seconds,
    })
}

fn parse_value(raw: &[String], key: &str) -> Option<String> {
    raw.windows(2)
        .find(|pair| pair[0] == key)
        .map(|pair| pair[1].clone())
}

fn absolute(flag: &str, value: String) -> Result<PathBuf, String> {
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err(format!("{flag} должен быть абсолютным путём"));
    }
    if path.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    }) {
        return Err(format!("{flag} содержит недопустимые компоненты"));
    }
    Ok(path)
}

fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|error| format!("не удалось открыть ассет: {error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("не удалось прочитать ассет: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = hex(hasher.finalize().as_ref());
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 не совпала: ожидалась {expected}, получена {actual}"
        ))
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

fn wait_for_exit(pid: u32, seconds: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if !process_alive(pid) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use ::windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use ::windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) };
    let Ok(handle) = handle else {
        // Процесс уже завершён или доступа нет: ждать нечего.
        return false;
    };
    let status = unsafe { WaitForSingleObject(handle, 0) };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if status == WAIT_OBJECT_0 {
        false
    } else {
        status == WAIT_TIMEOUT
    }
}

#[cfg(not(windows))]
fn process_alive(_pid: u32) -> bool {
    false
}

fn install_installer(asset: &Path, target: &Path, log: &Logger) -> Result<(), RunError> {
    let directory = target
        .parent()
        .ok_or_else(|| RunError::new(EXIT_INSTALL, "у целевого exe нет родительского каталога", log))?;
    log.message(&format!(
        "running installer {} /S /D={}",
        asset.display(),
        directory.display()
    ));
    let mut command = Command::new(asset);
    command.arg("/S").stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        // NSIS требует /D последним аргументом и без кавычек.
        command.raw_arg(format!("/D={}", directory.display()));
    }
    #[cfg(not(windows))]
    {
        let _ = directory;
    }
    let status = command.status().map_err(|error| {
        RunError::new(
            EXIT_INSTALL,
            format!("не удалось запустить установщик: {error}"),
            log,
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(RunError::new(
            EXIT_INSTALL,
            format!("установщик завершился с кодом {status}"),
            log,
        ))
    }
}

fn install_portable(options: &Options, log: &Logger) -> Result<(), RunError> {
    let extract_dir = options.workdir.join("extract");
    extract_zip(&options.asset, &extract_dir).map_err(|error| RunError::new(EXIT_EXTRACT, error, log))?;
    let new_exe = find_file(&extract_dir, "actify-rs.exe")
        .ok_or_else(|| RunError::new(EXIT_EXTRACT, "в portable-архиве нет actify-rs.exe", log))?;
    copy_with_retry(&new_exe, &options.target).map_err(|error| {
        RunError::new(
            EXIT_INSTALL,
            format!("не удалось заменить {}: {error}", options.target.display()),
            log,
        )
    })?;
    log.message(&format!("portable exe replaced: {}", options.target.display()));

    if let Some(directory) = options.target.parent() {
        for name in ["actify-updater.exe", "LICENSE", "README.md"] {
            if let Some(source) = find_file(&extract_dir, name) {
                let destination = directory.join(name);
                if destination == std::env::current_exe().unwrap_or_default() {
                    // Запущенный helper заменить нельзя; он обновится при следующем релизе.
                    log.message("skip replacing running helper");
                    continue;
                }
                if let Err(error) = fs::copy(&source, &destination) {
                    log.message(&format!("copy {name} failed: {error}"));
                }
            }
        }
    }
    Ok(())
}

fn extract_zip(archive: &Path, destination: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|error| format!("не удалось открыть архив: {error}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|error| format!("некорректный ZIP: {error}"))?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!("в архиве слишком много файлов: {}", zip.len()));
    }
    fs::create_dir_all(destination).map_err(|error| format!("не удалось создать каталог: {error}"))?;
    let mut total: u64 = 0;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| format!("не удалось прочитать элемент архива: {error}"))?;
        if entry.is_dir() {
            continue;
        }
        if entry.unix_mode().is_some_and(|mode| mode & 0o170000 == 0o120000) {
            return Err("архив содержит символическую ссылку".to_string());
        }
        total = total.saturating_add(entry.size());
        if total > MAX_ARCHIVE_BYTES {
            return Err("распакованный архив превышает лимит".to_string());
        }
        let relative = entry
            .enclosed_name()
            .ok_or("архив содержит небезопасный путь")?
            .to_path_buf();
        let output = destination.join(relative);
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("не удалось создать {}: {error}", parent.display()))?;
        }
        let mut writer =
            File::create(&output).map_err(|error| format!("не удалось создать файл: {error}"))?;
        std::io::copy(&mut entry, &mut writer)
            .map_err(|error| format!("не удалось распаковать файл: {error}"))?;
    }
    Ok(())
}

fn find_file(root: &Path, name: &str) -> Option<PathBuf> {
    let direct = root.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .is_some_and(|value| value.eq_ignore_ascii_case(name))
            {
                return Some(path);
            }
        }
    }
    None
}

fn copy_with_retry(source: &Path, destination: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..COPY_ATTEMPTS {
        match fs::copy(source, destination) {
            Ok(_) => return Ok(()),
            Err(error) => {
                last = Some(error);
                if attempt + 1 < COPY_ATTEMPTS {
                    thread::sleep(COPY_DELAY);
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("copy failed")))
}

fn restart(options: &Options, log: &Logger) -> Result<(), RunError> {
    let mut command = Command::new(&options.target);
    command.args(&options.restart_args).stdin(Stdio::null());
    if let Some(directory) = options.target.parent() {
        command.current_dir(directory);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    match command.spawn() {
        Ok(_) => {
            log.message("restarted");
            Ok(())
        }
        Err(error) => Err(RunError::new(
            EXIT_RESTART,
            format!("не удалось перезапустить приложение: {error}"),
            log,
        )),
    }
}

fn cleanup(workdir: &Path, log: &Logger) {
    for attempt in 0..20 {
        match fs::remove_dir_all(workdir) {
            Ok(()) => {
                log.message("workdir removed");
                return;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                if attempt + 1 == 20 {
                    log.message(&format!("cleanup failed: {error}"));
                } else {
                    thread::sleep(Duration::from_millis(200));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn base_args() -> Vec<String> {
        vec![
            "--pid".to_string(),
            "4321".to_string(),
            "--mode".to_string(),
            "portable".to_string(),
            "--asset".to_string(),
            r"C:\Temp\update\portable.zip".to_string(),
            "--target".to_string(),
            r"C:\Apps\actify-rs.exe".to_string(),
            "--workdir".to_string(),
            r"C:\Temp\Actify-update".to_string(),
            "--sha256".to_string(),
            "a".repeat(64),
            "--log".to_string(),
            r"C:\Temp\updater.log".to_string(),
        ]
    }

    #[test]
    fn parses_helper_arguments() {
        let options = parse_options(&base_args()).expect("options");
        assert_eq!(options.pid, 4321);
        assert_eq!(options.mode, Mode::Portable);
        assert_eq!(options.wait_seconds, DEFAULT_WAIT_SECONDS);
        assert!(options.restart_args.is_empty());
    }

    #[test]
    fn rejects_relative_paths_and_bad_checksums() {
        let mut args = base_args();
        let position = args
            .iter()
            .position(|value| value == r"C:\Apps\actify-rs.exe")
            .unwrap();
        args[position] = "actify-rs.exe".to_string();
        assert!(parse_options(&args).is_err());

        let mut args = base_args();
        let position = args.iter().position(|value| value.len() == 64).unwrap();
        args[position] = "xyz".to_string();
        assert!(parse_options(&args).is_err());
    }

    #[test]
    fn restart_arguments_are_limited_to_hidden() {
        let mut args = base_args();
        args.push("--restart-arg".to_string());
        args.push("--hidden".to_string());
        assert_eq!(
            parse_options(&args).expect("options").restart_args,
            vec!["--hidden"]
        );

        let mut args = base_args();
        args.push("--restart-arg".to_string());
        args.push("--diagnostics".to_string());
        assert!(parse_options(&args).is_err());
    }

    #[test]
    fn sha256_verification_accepts_matching_file() {
        let directory = tempfile::tempdir().expect("temp");
        let path = directory.path().join("asset.bin");
        fs::write(&path, b"actify").expect("write");
        let hash = hex(Sha256::digest(b"actify").as_ref());
        assert!(verify_sha256(&path, &hash).is_ok());
        assert!(verify_sha256(&path, &"0".repeat(64)).is_err());
    }

    #[test]
    fn find_file_searches_nested_directories() {
        let directory = tempfile::tempdir().expect("temp");
        let nested = directory.path().join("a").join("b");
        fs::create_dir_all(&nested).expect("dirs");
        fs::write(nested.join("actify-rs.exe"), b"exe").expect("write");
        assert!(find_file(directory.path(), "actify-rs.exe").is_some());
        assert!(find_file(directory.path(), "missing.exe").is_none());
    }
}
