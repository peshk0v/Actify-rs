//! Резолверы метаданных: оркестрация провайдеров, кэш, fallback и обложки.
//!
//! Порядок повторяет legacy `resolveTrackInfoUncached`: провайдерный резолвер по
//! платформе, затем cross-provider (iTunes + Яндекс, порог 145), затем
//! поисковая ссылка. Сеть абстрагирована трейтом [`Fetcher`], поэтому весь
//! конвейер проверяется офлайн на фикстурах.

pub mod html;
pub mod providers;
pub mod worker;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tracing::debug;

use crate::artwork::{ArtworkCache, validate_remote_artwork};
use crate::detect::normalize_metadata_text;
use crate::http::{self, Fetcher, ReqwestFetcher};
use crate::links;
use crate::model::Track;
use crate::platform::Platform;
use providers::ResolvedMetadata;

/// Кэш подтверждённых метаданных.
pub const METADATA_TTL_SUCCESS: Duration = Duration::from_secs(5 * 60);
/// Короткий негативный кэш, чтобы параллельные публикации не долбили API.
pub const METADATA_TTL_EMPTY: Duration = Duration::from_millis(1500);
/// Потолок кэша метаданных: долгий soak не должен расти бесконечно.
pub const METADATA_MAX_ENTRIES: usize = 256;

/// Ключ кэша (`resolvedMetadataKey`).
pub fn metadata_key(track: &Track) -> String {
    let title = normalize_metadata_text(&track.title);
    let artist = normalize_metadata_text(&track.artist);
    let album = normalize_metadata_text(track.album.as_deref().unwrap_or_default());
    let context = normalize_metadata_text(track.source_context.as_deref().unwrap_or_default());
    [
        track.session_key.as_str(),
        track.platform.key(),
        title.as_str(),
        artist.as_str(),
        album.as_str(),
        track.source_url.as_deref().unwrap_or_default(),
        context.as_str(),
    ]
    .join("\u{0}")
}

fn merge_media(target: &mut ResolvedMetadata, source: ResolvedMetadata) {
    if source.album.is_some() {
        target.album = source.album;
    }
    if source.art.is_some() {
        target.art = source.art;
        target.art_origin = source.art_origin;
    }
    if source.url.is_some() {
        target.url = source.url;
    }
}

/// Офлайн-фолбэк: только данные из снимка и поисковая ссылка.
pub fn offline_metadata(track: &Track) -> ResolvedMetadata {
    let mut metadata = ResolvedMetadata::default();
    if let Some(url) = track.source_url.as_deref().filter(|url| !url.trim().is_empty())
        && (track.platform == Platform::Browser || links::is_platform_source_url(track.platform, url))
    {
        metadata.url = Some(url.to_string());
    }
    if track.platform.is_development() {
        metadata.art = links::development_icon_url(track.platform).map(str::to_string);
        metadata.art_origin = providers::ArtworkOrigin::DevelopmentIcon;
        return metadata;
    }
    if metadata.url.is_none() {
        metadata.url = links::search_url(track.platform, &format!("{} {}", track.title, track.artist));
    }
    metadata
}

/// Резолвер с кэшем метаданных, кэшем обложек и client_id SoundCloud.
#[derive(Debug, Default)]
pub struct MetadataResolver {
    cache: HashMap<String, (ResolvedMetadata, Instant)>,
    artwork: ArtworkCache,
    soundcloud_client_id: Option<String>,
    soundcloud_client_id_resolved: bool,
}

impl MetadataResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    fn lookup(&self, key: &str, now: Instant) -> Option<ResolvedMetadata> {
        let (value, stored_at) = self.cache.get(key)?;
        let ttl = if value.has_data() {
            METADATA_TTL_SUCCESS
        } else {
            METADATA_TTL_EMPTY
        };
        (now.saturating_duration_since(*stored_at) < ttl).then(|| value.clone())
    }

    fn store(&mut self, key: String, value: ResolvedMetadata, now: Instant) {
        if self.cache.len() >= METADATA_MAX_ENTRIES {
            self.cache.retain(|_, (value, stored_at)| {
                let ttl = if value.has_data() {
                    METADATA_TTL_SUCCESS
                } else {
                    METADATA_TTL_EMPTY
                };
                now.saturating_duration_since(*stored_at) < ttl
            });
        }
        while self.cache.len() >= METADATA_MAX_ENTRIES {
            let oldest = self
                .cache
                .iter()
                .min_by_key(|(_, (_, stored_at))| *stored_at)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => {
                    self.cache.remove(&key);
                }
                None => break,
            }
        }
        self.cache.insert(key, (value, now));
    }

    /// Полный конвейер для трека. Ошибки сети не распространяются наружу.
    pub async fn resolve<F: Fetcher>(
        &mut self,
        fetcher: &F,
        track: &Track,
        now: Instant,
    ) -> ResolvedMetadata {
        let key = metadata_key(track);
        if let Some(value) = self.lookup(&key, now) {
            return value;
        }
        let mut value = self.resolve_uncached(fetcher, track).await;
        let confirmed = value.has_data();
        if let Some(art) = value.art.clone()
            && !validate_remote_artwork(fetcher, &mut self.artwork, &art, now).await
        {
            debug!(
                stage = "metadata.art_rejected_for_discord",
                platform = track.platform.key(),
                art = %art
            );
            value.art = None;
            value.art_origin = providers::ArtworkOrigin::None;
        }
        #[cfg(feature = "bing-fallback")]
        if value.art.is_none() {
            value.art = self.bing_artwork(fetcher, track, now).await;
            if value.art.is_some() {
                value.art_origin = providers::ArtworkOrigin::Bing;
                debug!(
                    stage = "metadata.art_fallback_accepted",
                    platform = track.platform.key()
                );
            }
        }
        if value.url.is_none() {
            value.url = links::search_url(track.platform, &format!("{} {}", track.title, track.artist));
        }
        self.store(key, value.clone(), now);
        // `confirmed` считается до подстановки поисковой ссылки: пустой ответ
        // провайдера должен кэшироваться на 1.5 с, как в legacy-таблице.
        if !confirmed && value.art.is_none() {
            debug!(stage = "metadata.unresolved", platform = track.platform.key());
        }
        value
    }

    /// Синхронная обёртка для поллера/презенса.
    pub fn resolve_blocking(&mut self, track: &Track, now: Instant) -> ResolvedMetadata {
        match ReqwestFetcher::new() {
            Ok(fetcher) => {
                http::block_on(self.resolve(&fetcher, track, now)).unwrap_or_else(|| offline_metadata(track))
            }
            Err(error) => {
                debug!(stage = "metadata.http_unavailable", error = %error);
                offline_metadata(track)
            }
        }
    }

    async fn resolve_uncached<F: Fetcher>(&mut self, fetcher: &F, track: &Track) -> ResolvedMetadata {
        let mut info = ResolvedMetadata::default();
        if let Some(url) = track.source_url.as_deref().filter(|url| !url.trim().is_empty()) {
            if track.platform == Platform::Browser || links::is_platform_source_url(track.platform, url) {
                info.url = Some(url.to_string());
            } else {
                debug!(
                    stage = "metadata.source_url_rejected",
                    platform = track.platform.key(),
                    url = %url
                );
            }
        }
        if track.platform.is_development() {
            info.art = links::development_icon_url(track.platform).map(str::to_string);
            return info;
        }
        let query = format!("{} {}", track.title, track.artist);
        match track.platform {
            Platform::Yandex => {
                if let Some(remote) = self.yandex(fetcher, &query).await {
                    merge_media(&mut info, remote);
                }
                if info.art.is_some() {
                    return info;
                }
            }
            Platform::Apple => {
                if let Some(remote) = self.apple(fetcher, &query, track).await {
                    merge_media(&mut info, remote);
                }
                if info.art.is_some() {
                    return info;
                }
            }
            Platform::YouTubeMusic | Platform::YouTube => {
                if let Some(remote) = self.youtube(fetcher, track).await {
                    info.url = remote.url;
                    info.art = remote.art;
                    info.art_origin = remote.art_origin;
                }
                if info.art.is_some() {
                    return info;
                }
            }
            Platform::SoundCloud => {
                if let Some(remote) = self.soundcloud(fetcher, track).await {
                    info = info.overlay(remote);
                }
                if info.art.is_some() {
                    return info;
                }
            }
            Platform::VkVideo
            | Platform::Rutube
            | Platform::Kinopoisk
            | Platform::Twitch
            | Platform::Kick
            | Platform::DisneyPlus
            | Platform::Netflix => {
                if let Some(remote) = self.video(fetcher, track).await {
                    info = info.overlay(remote);
                }
                if info.art.is_some() {
                    return info;
                }
            }
            _ => {}
        }
        if info.art.is_none()
            && let Some(best) = self.cross_provider(fetcher, track).await
        {
            info = info.overlay(best);
        }
        info
    }

    async fn yandex<F: Fetcher>(&self, fetcher: &F, query: &str) -> Option<ResolvedMetadata> {
        let url = format!(
            "https://api.music.yandex.net/search?text={}&type=track&page=0",
            links::encode_component(query)
        );
        let response = http::get(fetcher, &url).await.ok()?;
        providers::yandex_metadata(&response.text())
    }

    async fn apple<F: Fetcher>(&self, fetcher: &F, query: &str, track: &Track) -> Option<ResolvedMetadata> {
        let url = format!(
            "https://itunes.apple.com/search?term={}&entity=song&limit=10",
            links::encode_component(query)
        );
        if let Ok(response) = http::get(fetcher, &url).await
            && let Some(metadata) = providers::apple_metadata(&response.text(), &track.title, &track.artist)
            && metadata.art.is_some()
        {
            return Some(metadata);
        }
        let term = links::encode_component(&format!("{} {}", track.title, track.artist));
        let page = http::get_page(fetcher, &format!("https://music.apple.com/ru/search?term={term}"))
            .await
            .ok()?;
        providers::parse_apple_web_search(&page.text())
    }

    /// YouTube: сначала страница самого ролика (если браузер знает URL), затем
    /// поиск. Видео из браузера (`youtube.com/watch`) не должно зависеть от
    /// совпадения названия в поисковой выдаче: ID ролика уже в URL.
    async fn youtube<F: Fetcher>(&self, fetcher: &F, track: &Track) -> Option<ResolvedMetadata> {
        if let Some(url) = track.source_url.as_deref()
            && providers::youtube_id_from_url(url).is_some()
            && let Ok(page) = http::get_page(fetcher, url).await
            && let Some(remote) = providers::youtube_page_metadata(&page.text(), url)
        {
            return Some(remote);
        }
        if track.platform == Platform::YouTube
            && let Some(id) = track
                .source_url
                .as_deref()
                .and_then(providers::youtube_id_from_url)
        {
            let watch = format!("https://www.youtube.com/watch?v={id}");
            return Some(ResolvedMetadata {
                url: Some(watch),
                art: Some(providers::youtube_thumbnail_url(&id)),
                art_origin: providers::ArtworkOrigin::YouTube,
                ..ResolvedMetadata::default()
            });
        }
        let query = format!("{} {}", track.title, track.artist);
        let url = format!(
            "https://www.youtube.com/results?search_query={}",
            links::encode_component(&query)
        );
        let page = http::get_page(fetcher, &url).await.ok()?;
        providers::youtube_metadata(&page.text(), track.platform)
    }

    async fn soundcloud<F: Fetcher>(&mut self, fetcher: &F, track: &Track) -> Option<ResolvedMetadata> {
        let mut metadata = ResolvedMetadata::default();
        if let Some(url) = track
            .source_url
            .as_deref()
            .filter(|url| links::is_platform_source_url(Platform::SoundCloud, url))
            && let Ok(page) = http::get_page(fetcher, url).await
            && let Some(resolved) = providers::soundcloud_page_metadata(&page.text(), url)
        {
            metadata = metadata.overlay(resolved);
        }
        if metadata.art.is_some() {
            return Some(metadata);
        }
        let client_id = self.soundcloud_client_id(fetcher).await?;
        let title_query = links::encode_component(&track.title);
        let url = format!(
            "https://api-v2.soundcloud.com/search/tracks?q={title_query}&limit=10&client_id={client_id}"
        );
        let response = http::get(fetcher, &url).await.ok()?;
        let search = providers::soundcloud_search_metadata(&response.text(), &track.title, &track.artist)?;
        let metadata = metadata.overlay(search);
        metadata.has_data().then_some(metadata)
    }

    async fn soundcloud_client_id<F: Fetcher>(&mut self, fetcher: &F) -> Option<String> {
        if self.soundcloud_client_id_resolved {
            return self.soundcloud_client_id.clone();
        }
        self.soundcloud_client_id_resolved = true;
        let page = http::get_page(fetcher, "https://soundcloud.com").await.ok()?;
        for script in html::script_sources(&page.text(), "https://soundcloud.com") {
            let Ok(response) = http::get_page(fetcher, &script).await else {
                continue;
            };
            if let Some(client_id) = html::soundcloud_client_id(&response.text()) {
                self.soundcloud_client_id = Some(client_id.clone());
                return Some(client_id);
            }
        }
        None
    }

    async fn video<F: Fetcher>(&self, fetcher: &F, track: &Track) -> Option<ResolvedMetadata> {
        if track.platform.is_live()
            && let Some(url) = track.source_url.as_deref()
            && !links::is_platform_source_url(track.platform, url)
        {
            debug!(
                stage = "metadata.live_source_url_mismatch",
                platform = track.platform.key(),
                title = %track.title
            );
            return None;
        }
        let source_url = track
            .source_url
            .as_deref()
            .filter(|url| links::is_platform_source_url(track.platform, url));
        let direct = links::live_platform_url(track.platform, &track.title, &track.artist);
        let search = source_url
            .map(str::to_string)
            .or(direct)
            .or_else(|| links::search_url(track.platform, &track.title))?;
        let mut page = http::get_page(fetcher, &search).await.ok()?;
        let mut page_url = if page.final_url.trim().is_empty() {
            search.clone()
        } else {
            page.final_url.clone()
        };
        if track.platform == Platform::Rutube
            && page_url.to_lowercase().contains("/search/")
            && let Some(path) = html::rutube_video_path(&page.text())
            && let Ok(base) = url::Url::parse("https://rutube.ru")
            && let Ok(next) = base.join(&path)
            && let Ok(second) = http::get_page(fetcher, next.as_str()).await
        {
            page_url = if second.final_url.trim().is_empty() {
                next.to_string()
            } else {
                second.final_url.clone()
            };
            page = second;
        }
        providers::video_metadata(&page.text(), &page_url)
    }

    async fn cross_provider<F: Fetcher>(&self, fetcher: &F, track: &Track) -> Option<ResolvedMetadata> {
        if track.title.trim().is_empty()
            || track.artist.trim().is_empty()
            || track.platform.is_video()
            || track.platform.is_development()
        {
            return None;
        }
        let encoded = links::encode_component(&format!("{} {}", track.title, track.artist));
        let mut candidates = Vec::new();
        if let Ok(response) = http::get(
            fetcher,
            &format!("https://itunes.apple.com/search?term={encoded}&entity=song&limit=10"),
        )
        .await
        {
            candidates.extend(providers::itunes_cross_candidates(
                &response.text(),
                &track.title,
                &track.artist,
                track.duration_ms,
            ));
        }
        if let Ok(response) = http::get(
            fetcher,
            &format!("https://api.music.yandex.net/search?text={encoded}&type=track&page=0"),
        )
        .await
        {
            candidates.extend(providers::yandex_cross_candidates(
                &response.text(),
                &track.title,
                &track.artist,
                track.duration_ms,
            ));
        }
        providers::cross_provider_pick(candidates)
    }

    #[cfg(feature = "bing-fallback")]
    async fn bing_artwork<F: Fetcher>(&mut self, fetcher: &F, track: &Track, now: Instant) -> Option<String> {
        let query = format!(
            "{} {} {}",
            track.title,
            track.artist,
            track.platform.canonical_name()
        );
        let url = format!(
            "https://www.bing.com/images/search?q={}",
            links::encode_component(&query)
        );
        let page = http::get_page(fetcher, &url).await.ok()?;
        for candidate in html::bing_image_urls(&page.text()).into_iter().take(8) {
            if validate_remote_artwork(fetcher, &mut self.artwork, &candidate, now).await {
                return Some(candidate);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::{MockFetcher, response};
    use crate::model::MediaKind;

    fn track(platform: Platform, title: &str, artist: &str) -> Track {
        Track {
            title: title.to_string(),
            artist: artist.to_string(),
            album: None,
            platform,
            kind: platform.kind(),
            source: "source".to_string(),
            source_group: None,
            session_key: format!("session-{title}"),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms: 0,
            duration_ms: 194_000,
            paused: false,
            foreground: false,
            live: platform.is_live(),
        }
    }

    const YANDEX_JSON: &str = r#"{"result":{"tracks":{"results":[{
        "id":"12345","title":"VILLIAN","durationMs":194000,
        "coverUri":"avatars.yandex.net/get-music-content/1/%%",
        "artists":[{"name":"madk1d"}],
        "albums":[{"id":"777","title":"ДИНАСТИЯ","trackCount":1}]
    }]}}}"#;

    const ITUNES_JSON: &str = r#"{"results":[{
        "trackName":"VILLIAN","artistName":"madk1d","collectionName":"ДИНАСТИЯ",
        "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/1/100x100bb.jpg",
        "trackViewUrl":"https://music.apple.com/ru/album/villian/1?i=2",
        "collectionViewUrl":"https://music.apple.com/ru/album/dinastiya/1",
        "trackCount":12,"trackTimeMillis":194000
    }]}"#;

    const YANDEX_ART: &str = "https://avatars.yandex.net/get-music-content/1/600x600";

    #[test]
    fn metadata_cache_is_bounded() {
        let now = Instant::now();
        let mut resolver = MetadataResolver::new();
        for index in 0..(METADATA_MAX_ENTRIES + 10) {
            resolver.store(format!("key-{index}"), ResolvedMetadata::default(), now);
        }
        assert_eq!(resolver.cache_len(), METADATA_MAX_ENTRIES);
    }

    #[test]
    fn metadata_key_is_session_scoped() {
        let first = track(Platform::Yandex, "VILLIAN", "madk1d");
        let mut second = first.clone();
        second.session_key = "other".to_string();
        assert_ne!(metadata_key(&first), metadata_key(&second));
        assert!(metadata_key(&first).contains("yandex"));
        let mut third = first.clone();
        third.title = "  VILLIAN  ".to_string();
        assert_eq!(metadata_key(&first), metadata_key(&third));
    }

    #[test]
    fn offline_metadata_keeps_provider_url_and_search_fallback() {
        let mut item = track(Platform::Spotify, "Song", "Artist");
        item.source_url = Some("https://open.spotify.com/track/1".to_string());
        let metadata = offline_metadata(&item);
        assert_eq!(metadata.url.as_deref(), Some("https://open.spotify.com/track/1"));

        let mut rejected = track(Platform::Spotify, "Song", "Artist");
        rejected.source_url = Some("https://example.com/track/1".to_string());
        assert_eq!(
            offline_metadata(&rejected).url.as_deref(),
            Some("https://open.spotify.com/search/Song%20Artist")
        );

        let ide = track(Platform::IntelliJ, "main.rs", "Actify");
        let metadata = offline_metadata(&ide);
        assert!(metadata.art.is_some());
        assert!(metadata.url.is_none());
    }

    fn yandex_fetcher() -> MockFetcher {
        MockFetcher::default()
            .with(
                "https://api.music.yandex.net/search?text=VILLIAN%20madk1d&type=track&page=0",
                response(200, "application/json", YANDEX_JSON),
            )
            .with(YANDEX_ART, response(200, "image/jpeg", "bytes"))
    }

    #[tokio::test]
    async fn yandex_flow_resolves_art_album_and_track_url() {
        let fetcher = yandex_fetcher();
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Yandex, "VILLIAN", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(metadata.art.as_deref(), Some(YANDEX_ART));
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.yandex.ru/album/777/track/12345")
        );
        assert_eq!(resolver.cache_len(), 1);
    }

    #[tokio::test]
    async fn successful_metadata_is_cached_without_new_requests() {
        let fetcher = yandex_fetcher();
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Yandex, "VILLIAN", "madk1d");
        let now = Instant::now();
        resolver.resolve(&fetcher, &item, now).await;
        let requests_after_first = fetcher.requests.lock().map(|items| items.len()).unwrap_or(0);
        let cached = resolver
            .resolve(&fetcher, &item, now + METADATA_TTL_SUCCESS / 2)
            .await;
        assert_eq!(cached.art.as_deref(), Some(YANDEX_ART));
        assert_eq!(
            fetcher.requests.lock().map(|items| items.len()).unwrap_or(0),
            requests_after_first
        );
        let _ = resolver
            .resolve(&fetcher, &item, now + METADATA_TTL_SUCCESS)
            .await;
    }

    #[tokio::test]
    async fn apple_flow_normalizes_artwork_and_uses_collection_url() {
        let fetcher = MockFetcher::default()
            .with(
                "https://itunes.apple.com/search?term=VILLIAN%20madk1d&entity=song&limit=10",
                response(200, "application/json", ITUNES_JSON),
            )
            .with(
                "https://is1-ssl.mzstatic.com/image/thumb/1/600x600bb.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Apple, "VILLIAN", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/1/600x600bb.jpg")
        );
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.apple.com/ru/album/dinastiya/1")
        );
    }

    #[tokio::test]
    async fn apple_web_search_is_used_when_itunes_has_no_strict_hit() {
        let html = r#"<a href="https://music.apple.com/ru/album/Actify/9?i=8">
            <img srcset="https://is1-ssl.mzstatic.com/image/thumb/9/100x100bb.jpg 1x"></a>"#;
        let fetcher = MockFetcher::default()
            .with(
                "https://itunes.apple.com/search?term=VILLIAN%20madk1d&entity=song&limit=10",
                response(200, "application/json", ITUNES_JSON),
            )
            .with(
                "https://music.apple.com/ru/search?term=Missing%20title%20madk1d",
                response(200, "text/html", html),
            )
            .with(
                "https://is1-ssl.mzstatic.com/image/thumb/9/600x600bb.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Apple, "Missing title", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(metadata.album.as_deref(), Some("Actify"));
        assert!(metadata.url.unwrap_or_default().contains("music.apple.com"));
    }

    #[tokio::test]
    async fn youtube_flow_builds_watch_url_and_art() {
        let html = r#"{"videoRenderer":{"videoId":"dQw4w9WgXcQ"}}"#;
        let fetcher = MockFetcher::default()
            .with(
                "https://www.youtube.com/results?search_query=VILLIAN%20madk1d",
                response(200, "text/html", html),
            )
            .with(
                "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::YouTubeMusic, "VILLIAN", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
    }

    #[tokio::test]
    async fn youtube_video_page_is_resolved_from_its_own_url() {
        let page = r#"<head><meta property="og:title" content="Клип - YouTube"></head>"#;
        let fetcher = MockFetcher::default()
            .with(
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                response(200, "text/html", page),
            )
            .with(
                "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let mut item = track(Platform::YouTube, "Клип", "");
        item.source_url = Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string());
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
        assert_eq!(metadata.art_origin, providers::ArtworkOrigin::YouTube);
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
    }

    #[tokio::test]
    async fn soundcloud_flow_uses_page_metadata_first() {
        let page = r#"<html><head>
            <meta property="og:title" content="VILLIAN by madk1d">
            <meta property="og:image" content="https://i1.sndcdn.com/artworks-1-large.jpg">
            <meta property="og:url" content="https://soundcloud.com/wwoowwoo/villian">
            </head></html>"#;
        let fetcher = MockFetcher::default()
            .with(
                "https://soundcloud.com/wwoowwoo/villian",
                response(200, "text/html", page),
            )
            .with(
                "https://i1.sndcdn.com/artworks-1-large.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let mut item = track(Platform::SoundCloud, "VILLIAN", "madk1d");
        item.source_url = Some("https://soundcloud.com/wwoowwoo/villian".to_string());
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://i1.sndcdn.com/artworks-1-large.jpg")
        );
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://soundcloud.com/wwoowwoo/villian")
        );
    }

    #[tokio::test]
    async fn video_flow_uses_search_page_open_graph() {
        let html = r#"<head>
            <meta property="og:title" content="Коп-звезда (2026) смотреть сериал онлайн">
            <meta property="og:image" content="https://avatars.mds.yandex.net/kp.jpg">
            <meta property="og:url" content="https://www.kinopoisk.ru/series/123/">
            </head>"#;
        let fetcher = MockFetcher::default()
            .with(
                "https://www.kinopoisk.ru/index.php?kp_query=%D0%9A%D0%BE%D0%BF-%D0%B7%D0%B2%D0%B5%D0%B7%D0%B4%D0%B0",
                response(200, "text/html", html),
            )
            .with(
                "https://avatars.mds.yandex.net/kp.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Kinopoisk, "Коп-звезда", "");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://www.kinopoisk.ru/series/123/")
        );
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://avatars.mds.yandex.net/kp.jpg")
        );
    }

    #[tokio::test]
    async fn kick_live_uses_channel_url_instead_of_search() {
        let html = r#"<meta property="og:title" content="JesusAVGN">
            <meta property="og:image" content="https://kick.com/img/avatar.jpg">"#;
        let fetcher = MockFetcher::default()
            .with("https://kick.com/JesusAVGN", response(200, "text/html", html))
            .with(
                "https://kick.com/img/avatar.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Kick, "JesusAVGN Stream - Watch Live on Kick", "");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(metadata.art.as_deref(), Some("https://kick.com/img/avatar.jpg"));
    }

    #[tokio::test]
    async fn live_source_url_mismatch_is_rejected() {
        let mut item = track(Platform::Twitch, "Stream", "grp");
        item.source_url = Some("https://kick.com/someone".to_string());
        let fetcher = MockFetcher::default();
        let mut resolver = MetadataResolver::new();
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://www.twitch.tv/search?term=Stream%20grp")
        );
        assert!(metadata.art.is_none());
    }

    #[tokio::test]
    async fn cross_provider_fills_missing_art_for_music_platform() {
        let fetcher = MockFetcher::default()
            .with(
                "https://itunes.apple.com/search?term=VILLIAN%20madk1d&entity=song&limit=10",
                response(200, "application/json", ITUNES_JSON),
            )
            .with(
                "https://api.music.yandex.net/search?text=VILLIAN%20madk1d&type=track&page=0",
                response(200, "application/json", YANDEX_JSON),
            )
            .with(
                "https://is1-ssl.mzstatic.com/image/thumb/1/600x600bb.jpg",
                response(200, "image/jpeg", "bytes"),
            );
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Deezer, "VILLIAN", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert!(metadata.art.is_some());
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
    }

    #[tokio::test]
    async fn offline_resolution_falls_back_to_search_url() {
        let fetcher = MockFetcher::default();
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Deezer, "VILLIAN", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://www.deezer.com/search/VILLIAN%20madk1d")
        );
        assert!(metadata.art.is_none());
        assert_eq!(resolver.cache_len(), 1);
    }

    #[tokio::test]
    async fn invalid_artwork_is_dropped_after_validation() {
        let fetcher = MockFetcher::default()
            .with(
                "https://api.music.yandex.net/search?text=VILLIAN%20madk1d&type=track&page=0",
                response(200, "application/json", YANDEX_JSON),
            )
            .with(YANDEX_ART, response(404, "text/html", ""))
            .with(YANDEX_ART, response(404, "text/html", ""));
        let mut resolver = MetadataResolver::new();
        let item = track(Platform::Yandex, "VILLIAN", "madk1d");
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert!(metadata.art.is_none());
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.yandex.ru/album/777/track/12345")
        );
    }

    #[tokio::test]
    async fn development_tracks_get_icon_and_no_search_url() {
        let item = track(Platform::VsCode, "main.rs", "Actify");
        let fetcher = MockFetcher::default();
        let mut resolver = MetadataResolver::new();
        let metadata = resolver.resolve(&fetcher, &item, Instant::now()).await;
        assert!(metadata.art.is_none(), "icon must be validated before use");
        assert!(metadata.url.is_none());
        assert_eq!(item.kind, MediaKind::Development);
        assert!(links::development_icon_url(Platform::VsCode).is_some());
    }
}
