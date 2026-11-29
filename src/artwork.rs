//! Проверка и кэш обложек.
//!
//! Для Discord `assets.large_image` должен быть публичным `http(s)`-URL: loopback
//! и приватные адреса запрещены (в том числе потому, что локальный арт-сервер
//! существует только для UI). Успех кэшируется на 15 минут, провал — на 30 с.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;
use sha2::{Digest, Sha256};
use url::Url;

use crate::http::{self, Fetcher};

/// TTL успешной проверки.
pub const ARTWORK_TTL_SUCCESS: Duration = Duration::from_secs(15 * 60);
/// TTL неуспешной проверки.
pub const ARTWORK_TTL_FAILURE: Duration = Duration::from_secs(30);
/// Максимальный размер SMTC thumbnail (защита от плееров с огромным artwork).
pub const SMTC_THUMBNAIL_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Сколько локальных обложек держать на диске.
pub const LOCAL_THUMBNAIL_KEEP: usize = 64;
/// Потолок кэша проверок обложек (url → bool).
pub const ARTWORK_MAX_ENTRIES: usize = 512;

/// Почему URL обложки не подходит для Discord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkRejection {
    UnsupportedScheme,
    MissingHost,
    Loopback,
    Private,
    Unspecified,
}

fn image_extension_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)\.(?:png|jpe?g|webp|gif)(?:\?|$)").expect("static image extension regex")
    })
}

fn classify_ip(address: IpAddr) -> Option<ArtworkRejection> {
    match address {
        IpAddr::V4(address) => classify_v4(address),
        IpAddr::V6(address) => classify_v6(address),
    }
}

fn classify_v4(address: Ipv4Addr) -> Option<ArtworkRejection> {
    let octets = address.octets();
    if address.is_loopback() {
        return Some(ArtworkRejection::Loopback);
    }
    if address.is_unspecified() {
        return Some(ArtworkRejection::Unspecified);
    }
    if address.is_private() || address.is_link_local() || octets[0] == 100 && (octets[1] & 0b1100_0000) == 64
    {
        return Some(ArtworkRejection::Private);
    }
    // 0.0.0.0/8 — «этот хост», не публичный адрес.
    if octets[0] == 0 {
        return Some(ArtworkRejection::Unspecified);
    }
    None
}

fn classify_v6(address: Ipv6Addr) -> Option<ArtworkRejection> {
    if address.is_loopback() {
        return Some(ArtworkRejection::Loopback);
    }
    if address.is_unspecified() {
        return Some(ArtworkRejection::Unspecified);
    }
    let segments = address.segments();
    // fc00::/7 (unique local), fe80::/10 (link-local).
    if segments[0] & 0xfe00 == 0xfc00 || segments[0] & 0xffc0 == 0xfe80 {
        return Some(ArtworkRejection::Private);
    }
    if let Some(mapped) = address.to_ipv4_mapped() {
        return classify_v4(mapped);
    }
    None
}

fn is_local_hostname(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    host.eq_ignore_ascii_case("localhost")
        || host.to_lowercase().ends_with(".localhost")
        || host.to_lowercase().ends_with(".local")
}

/// Проверяет, что URL можно отдавать Discord как обложку.
pub fn check_artwork_url(value: &str) -> Result<Url, ArtworkRejection> {
    let url = Url::parse(value.trim()).map_err(|_| ArtworkRejection::UnsupportedScheme)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ArtworkRejection::UnsupportedScheme);
    }
    let host = url.host_str().ok_or(ArtworkRejection::MissingHost)?;
    if host.is_empty() {
        return Err(ArtworkRejection::MissingHost);
    }
    if let Some(address) = url.host().and_then(|host| match host {
        url::Host::Ipv4(address) => Some(IpAddr::V4(address)),
        url::Host::Ipv6(address) => Some(IpAddr::V6(address)),
        url::Host::Domain(_) => None,
    }) && let Some(rejection) = classify_ip(address)
    {
        return Err(rejection);
    }
    if is_local_hostname(host) {
        return Err(ArtworkRejection::Loopback);
    }
    Ok(url)
}

/// Быстрая проверка без сети.
pub fn is_public_artwork_url(value: &str) -> bool {
    check_artwork_url(value).is_ok()
}

pub fn has_image_extension(value: &str) -> bool {
    image_extension_pattern().is_match(value)
}

/// Кэш результатов проверки обложек (положительный и отрицательный).
#[derive(Debug, Default)]
pub struct ArtworkCache {
    entries: HashMap<String, (bool, Instant)>,
}

impl ArtworkCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, url: &str, now: Instant) -> Option<bool> {
        let (valid, at) = self.entries.get(url)?;
        let ttl = if *valid {
            ARTWORK_TTL_SUCCESS
        } else {
            ARTWORK_TTL_FAILURE
        };
        (now.saturating_duration_since(*at) < ttl).then_some(*valid)
    }

    pub fn store(&mut self, url: &str, valid: bool, now: Instant) {
        if self.entries.len() >= ARTWORK_MAX_ENTRIES {
            self.entries.retain(|_, (valid, stored_at)| {
                let ttl = if *valid {
                    ARTWORK_TTL_SUCCESS
                } else {
                    ARTWORK_TTL_FAILURE
                };
                now.saturating_duration_since(*stored_at) < ttl
            });
        }
        while self.entries.len() >= ARTWORK_MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (_, stored_at))| *stored_at)
                .map(|(url, _)| url.clone());
            match oldest {
                Some(url) => {
                    self.entries.remove(&url);
                }
                None => break,
            }
        }
        self.entries.insert(url.to_string(), (valid, now));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Полная проверка обложки с сетью (HEAD, при необходимости GET с Range).
///
/// HEAD может не поддерживаться CDN или падать по транспорту — в этом случае
/// обязателен GET с `Range`, иначе валидная обложка ошибочно считается битой.
pub async fn validate_remote_artwork<F: Fetcher>(
    fetcher: &F,
    cache: &mut ArtworkCache,
    url: &str,
    now: Instant,
) -> bool {
    if check_artwork_url(url).is_err() {
        return false;
    }
    if let Some(valid) = cache.get(url, now) {
        return valid;
    }
    let head_valid = match http::head(fetcher, url).await {
        Ok(head) if head.ok() => {
            let content_type = head
                .content_type
                .as_deref()
                .map(str::to_lowercase)
                .unwrap_or_default();
            content_type.starts_with("image/") || (content_type.is_empty() && has_image_extension(url))
        }
        _ => false,
    };
    let valid = if head_valid {
        true
    } else {
        match http::get_range(fetcher, url).await {
            Ok(response) => {
                let content_type = response
                    .content_type
                    .as_deref()
                    .map(str::to_lowercase)
                    .unwrap_or_default();
                response.ok() && (content_type.starts_with("image/") || has_image_extension(url))
            }
            Err(_) => false,
        }
    };
    cache.store(url, valid, now);
    valid
}

/// Сохраняет SMTC thumbnail в локальный кэш и возвращает путь.
///
/// Имя файла — SHA-256 байтов, поэтому одинаковый thumbnail не перезаписывается
/// каждый тик (legacy писал `current-art.jpg` при каждом опросе).
pub fn store_local_thumbnail(bytes: &[u8]) -> Option<PathBuf> {
    store_local_thumbnail_in(&crate::paths::media_cache_dir(), bytes)
}

/// То же, но в указанный каталог (для тестов и изоляции кэша).
pub fn store_local_thumbnail_in(directory: &Path, bytes: &[u8]) -> Option<PathBuf> {
    if bytes.is_empty() || bytes.len() > SMTC_THUMBNAIL_MAX_BYTES {
        return None;
    }
    std::fs::create_dir_all(directory).ok()?;
    let digest = Sha256::digest(bytes);
    let mut name = String::with_capacity(80);
    name.push_str("smtc-");
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(name, "{byte:02x}");
    }
    name.push_str(".img");
    let target = directory.join(name);
    if std::fs::metadata(&target).is_ok_and(|meta| meta.len() == bytes.len() as u64) {
        return Some(target);
    }
    std::fs::write(&target, bytes).ok()?;
    prune_local_thumbnails(directory, LOCAL_THUMBNAIL_KEEP);
    Some(target)
}

/// Оставляет `keep` самых свежих `smtc-*.img`; остальные удаляет.
pub fn prune_local_thumbnails(directory: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("smtc-"))
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((entry.path(), modified))
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    for (path, _) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
}

/// `file:///C:/path` для локальной обложки.
pub fn file_url(path: &Path) -> Option<String> {
    let value = path.to_str()?.replace('\\', "/");
    if value.starts_with('/') {
        Some(format!("file://{value}"))
    } else {
        Some(format!("file:///{value}"))
    }
}

/// Путь из локального `file://`-URL (только для UI, не для Discord).
pub fn local_artwork_path(value: &str) -> Option<PathBuf> {
    let rest = value.trim().strip_prefix("file://")?;
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    if rest.is_empty() {
        return None;
    }
    Some(PathBuf::from(rest.replace('/', "\\")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_and_private_addresses_are_rejected() {
        for url in [
            "http://localhost/art.jpg",
            "http://127.0.0.1/art.jpg",
            "http://127.1.2.3/art.jpg",
            "http://[::1]/art.jpg",
            "http://10.0.0.5/art.jpg",
            "http://172.16.5.4/art.jpg",
            "http://172.31.255.1/art.jpg",
            "http://192.168.1.10/art.jpg",
            "http://169.254.1.1/art.jpg",
            "http://0.0.0.0/art.jpg",
            "http://[fd00::1]/art.jpg",
            "http://[fe80::1]/art.jpg",
            "http://printer.local/art.jpg",
            "http://sub.localhost/art.jpg",
        ] {
            assert!(!is_public_artwork_url(url), "{url} must be rejected as local");
        }
    }

    #[test]
    fn public_https_urls_are_allowed() {
        for url in [
            "https://i.scdn.co/image/abc",
            "https://avatars.yandex.net/get-music-content/1/600x600",
            "https://172.32.0.1/art.jpg",
            "https://8.8.8.8/art.jpg",
            "http://example.com/art.png",
        ] {
            assert!(is_public_artwork_url(url), "{url} must be allowed");
        }
    }

    #[test]
    fn non_http_schemes_and_missing_hosts_are_rejected() {
        assert_eq!(
            check_artwork_url("file:///C:/art.jpg"),
            Err(ArtworkRejection::UnsupportedScheme)
        );
        assert_eq!(
            check_artwork_url("ftp://example.com/art.jpg"),
            Err(ArtworkRejection::UnsupportedScheme)
        );
        assert_eq!(
            check_artwork_url("not a url"),
            Err(ArtworkRejection::UnsupportedScheme)
        );
        assert_eq!(
            check_artwork_url("https://127.0.0.1"),
            Err(ArtworkRejection::Loopback)
        );
    }

    #[test]
    fn image_extensions_are_recognized() {
        assert!(has_image_extension("https://example.com/a.JPG"));
        assert!(has_image_extension("https://example.com/a.webp?x=1"));
        assert!(!has_image_extension("https://example.com/a.mp4"));
        assert!(!has_image_extension("https://example.com/image"));
    }

    #[test]
    fn cache_honours_positive_and_negative_ttls() {
        let now = Instant::now();
        let mut cache = ArtworkCache::new();
        assert!(cache.get("https://example.com/a.jpg", now).is_none());
        cache.store("https://example.com/a.jpg", true, now);
        cache.store("https://example.com/b.jpg", false, now);
        assert_eq!(
            cache.get("https://example.com/a.jpg", now + ARTWORK_TTL_SUCCESS / 2),
            Some(true)
        );
        assert_eq!(
            cache.get("https://example.com/b.jpg", now + ARTWORK_TTL_FAILURE / 2),
            Some(false)
        );
        assert!(
            cache
                .get("https://example.com/a.jpg", now + ARTWORK_TTL_SUCCESS)
                .is_none()
        );
        assert!(
            cache
                .get("https://example.com/b.jpg", now + ARTWORK_TTL_FAILURE)
                .is_none()
        );
        assert_eq!(cache.len(), 2);
        assert!(!cache.is_empty());
    }

    #[test]
    fn artwork_cache_is_bounded() {
        let now = Instant::now();
        let mut cache = ArtworkCache::new();
        for index in 0..(ARTWORK_MAX_ENTRIES + 20) {
            cache.store(&format!("https://example.com/{index}.jpg"), true, now);
        }
        assert_eq!(cache.len(), ARTWORK_MAX_ENTRIES);
    }

    #[test]
    fn local_thumbnails_are_content_addressed_and_roundtrip() {
        let directory = tempfile::tempdir().expect("tempdir");
        let first = store_local_thumbnail_in(directory.path(), b"jpeg-bytes").expect("stored");
        assert!(first.exists());
        let second = store_local_thumbnail_in(directory.path(), b"jpeg-bytes").expect("stored");
        assert_eq!(first, second, "identical thumbnail must reuse the file");
        assert!(store_local_thumbnail_in(directory.path(), b"").is_none());
        assert_eq!(std::fs::read(&first).expect("read"), b"jpeg-bytes");

        let url = file_url(&first).expect("file url");
        assert!(url.starts_with("file:///"), "{url}");
        assert_eq!(local_artwork_path(&url), Some(first));
        assert_eq!(local_artwork_path("https://example.com/a.jpg"), None);
        assert_eq!(local_artwork_path("file://"), None);
    }

    #[test]
    fn local_thumbnail_cache_is_pruned_to_the_limit() {
        let directory = tempfile::tempdir().expect("tempdir");
        for index in 0..6u8 {
            store_local_thumbnail_in(directory.path(), &[index; 8]).expect("stored");
        }
        prune_local_thumbnails(directory.path(), 2);
        let files = std::fs::read_dir(directory.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .count();
        assert_eq!(files, 2);
    }

    mod network {
        use super::*;
        use crate::http::HttpResponse;
        use crate::http::testing::{MockFetcher, response};

        #[tokio::test]
        async fn head_with_image_content_type_is_enough() {
            let fetcher = MockFetcher::default().with(
                "https://example.com/art.jpg",
                response(200, "image/jpeg", "bytes"),
            );
            let mut cache = ArtworkCache::new();
            assert!(
                validate_remote_artwork(
                    &fetcher,
                    &mut cache,
                    "https://example.com/art.jpg",
                    Instant::now()
                )
                .await
            );
        }

        #[tokio::test]
        async fn wrong_or_missing_content_type_falls_back_to_range_get() {
            let fetcher = MockFetcher::default()
                .with("https://example.com/art", response(200, "text/html", "<html>"))
                .with("https://example.com/art", response(206, "image/png", "bytes"));
            let mut cache = ArtworkCache::new();
            assert!(
                validate_remote_artwork(&fetcher, &mut cache, "https://example.com/art", Instant::now())
                    .await
            );
        }

        #[tokio::test]
        async fn failing_responses_are_cached_as_invalid() {
            let fetcher = MockFetcher::default()
                .with("https://example.com/404.jpg", response(404, "text/html", ""))
                .with("https://example.com/404.jpg", response(404, "text/html", ""));
            let mut cache = ArtworkCache::new();
            assert!(
                !validate_remote_artwork(
                    &fetcher,
                    &mut cache,
                    "https://example.com/404.jpg",
                    Instant::now()
                )
                .await
            );
            assert_eq!(
                cache.get("https://example.com/404.jpg", Instant::now()),
                Some(false)
            );
        }

        #[tokio::test]
        async fn local_urls_are_rejected_without_requests() {
            let fetcher = MockFetcher::default();
            let mut cache = ArtworkCache::new();
            assert!(
                !validate_remote_artwork(&fetcher, &mut cache, "http://127.0.0.1/art.jpg", Instant::now())
                    .await
            );
            assert!(
                fetcher
                    .requests
                    .lock()
                    .map(|items| items.is_empty())
                    .unwrap_or(false)
            );
        }

        #[tokio::test]
        async fn head_transport_error_falls_back_to_range_get() {
            struct HeadFails;

            impl crate::http::Fetcher for HeadFails {
                async fn fetch(
                    &self,
                    method: crate::http::Method,
                    _url: &str,
                    _headers: &[(&str, &str)],
                ) -> Result<HttpResponse, crate::http::HttpError> {
                    match method {
                        crate::http::Method::Head => Err(crate::http::HttpError::Transport(
                            "HEAD not supported".to_string(),
                        )),
                        crate::http::Method::Get => Ok(response(206, "image/jpeg", "bytes")),
                    }
                }
            }

            let mut cache = ArtworkCache::new();
            assert!(
                validate_remote_artwork(&HeadFails, &mut cache, "https://example.com/art", Instant::now())
                    .await
            );
            assert_eq!(cache.get("https://example.com/art", Instant::now()), Some(true));
        }

        #[tokio::test]
        async fn cached_success_skips_the_network() {
            let fetcher = MockFetcher::default();
            let mut cache = ArtworkCache::new();
            let now = Instant::now();
            cache.store("https://example.com/art.jpg", true, now);
            assert!(validate_remote_artwork(&fetcher, &mut cache, "https://example.com/art.jpg", now).await);
            let response: HttpResponse = response(200, "image/jpeg", "");
            assert!(response.is_image());
        }
    }
}
