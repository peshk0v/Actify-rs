//! Провайдерные парсеры метаданных: Яндекс, Apple/iTunes, YouTube, SoundCloud,
//! страницы видео и cross-provider fallback.
//!
//! Все функции чистые: на вход JSON/HTML, на выход [`ResolvedMetadata`]. Сеть
//! живёт в [`super::MetadataResolver`], поэтому парсеры проверяются офлайн.

use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::browser::classify::external_match_score;
use crate::detect::normalize_metadata_text;
use crate::metadata::html::{decode_percent, html_meta, soundcloud_publisher_artist, youtube_video_id};
use crate::platform::Platform;

/// Откуда взята обложка: для диагностики и логов.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArtworkOrigin {
    #[default]
    None,
    Yandex,
    Apple,
    YouTube,
    SoundCloud,
    OpenGraph,
    Bing,
    DevelopmentIcon,
    Smtc,
}

impl ArtworkOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Yandex => "yandex-cover-uri",
            Self::Apple => "apple-artwork",
            Self::YouTube => "youtube-thumbnail",
            Self::SoundCloud => "soundcloud-artwork",
            Self::OpenGraph => "open-graph",
            Self::Bing => "bing-images",
            Self::DevelopmentIcon => "development-icon",
            Self::Smtc => "smtc-thumbnail",
        }
    }
}

/// Разрешённые метаданные трека. `None` означает «источник ничего не дал».
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedMetadata {
    pub url: Option<String>,
    pub art: Option<String>,
    pub album: Option<String>,
    pub artist: Option<String>,
    pub title: Option<String>,
    pub art_origin: ArtworkOrigin,
}

impl ResolvedMetadata {
    pub fn has_data(&self) -> bool {
        self.art.is_some()
            || self.url.is_some()
            || self.album.is_some()
            || self.artist.is_some()
            || self.title.is_some()
    }

    /// Дополняет текущие метаданные значениями из `overlay`.
    pub fn overlay(mut self, overlay: ResolvedMetadata) -> Self {
        if overlay.url.is_some() {
            self.url = overlay.url;
        }
        if overlay.art.is_some() {
            self.art = overlay.art;
            self.art_origin = overlay.art_origin;
        }
        if overlay.album.is_some() {
            self.album = overlay.album;
        }
        if overlay.artist.is_some() {
            self.artist = overlay.artist;
        }
        if overlay.title.is_some() {
            self.title = overlay.title;
        }
        self
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn number(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(value) => value.as_i64().or_else(|| value.as_f64().map(|item| item as i64)),
        Value::String(value) => value.parse().ok(),
        _ => None,
    }
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Трек из ответа поиска Яндекс Музыки.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct YandexTrack {
    pub id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album_id: Option<String>,
    pub album_title: Option<String>,
    pub track_count: u64,
    pub cover_uri: Option<String>,
    pub duration_ms: u64,
}

/// `coverUri` → публичный HTTPS-URL обложки 600×600.
///
/// Yandex API отдаёт `avatars.yandex.net/.../%%` (шаблон размера), иногда уже
/// готовый `https://.../300x300` или URL без шаблона. Все три формы должны
/// давать валидный HTTPS-адрес: иначе обложка пропадает на валидации.
pub fn yandex_cover_url(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.is_empty() {
        return None;
    }
    let without_scheme = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))
        .unwrap_or(uri)
        .trim_start_matches("//")
        .trim();
    if without_scheme.is_empty() {
        return None;
    }
    let sized = if without_scheme.contains("%%") {
        without_scheme.replace("%%", "600x600")
    } else if cover_size_pattern().is_match(without_scheme) {
        without_scheme.to_string()
    } else {
        format!("{without_scheme}/600x600")
    };
    Some(format!("https://{sized}"))
}

fn cover_size_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?i)\d+x\d+(?:\?.*)?$").expect("static cover size regex"))
}

/// Ссылка на трек/альбом в Яндекс Музыке.
pub fn yandex_track_url(track: &YandexTrack) -> Option<String> {
    let album_id = track.album_id.as_deref()?;
    let track_id = track.id.as_deref()?;
    if track.track_count > 1 {
        Some(format!("https://music.yandex.ru/album/{album_id}"))
    } else {
        Some(format!(
            "https://music.yandex.ru/album/{album_id}/track/{track_id}"
        ))
    }
}

/// Разбирает ответ `api.music.yandex.net/search`.
pub fn parse_yandex_tracks(json: &str) -> Vec<YandexTrack> {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let results = value
        .get("result")
        .and_then(|result| result.get("tracks"))
        .map(|tracks| array(tracks, "results"))
        .unwrap_or(&[]);
    results
        .iter()
        .map(|item| {
            let album = item
                .get("albums")
                .and_then(|albums| albums.as_array())
                .and_then(|albums| albums.first());
            let artist = item
                .get("artists")
                .and_then(Value::as_array)
                .map(|artists| {
                    artists
                        .iter()
                        .filter_map(|artist| text(artist.get("name")))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            YandexTrack {
                id: text(item.get("id")),
                title: text(item.get("title")).unwrap_or_default(),
                artist,
                album_id: album.and_then(|album| text(album.get("id"))),
                album_title: album.and_then(|album| text(album.get("title"))),
                track_count: album
                    .and_then(|album| number(album.get("trackCount")))
                    .unwrap_or(0)
                    .max(0) as u64,
                cover_uri: text(item.get("coverUri")),
                duration_ms: number(item.get("durationMs")).unwrap_or(0).max(0) as u64,
            }
        })
        .collect()
}

/// Метаданные первого результата Яндекса.
pub fn yandex_metadata(json: &str) -> Option<ResolvedMetadata> {
    let track = parse_yandex_tracks(json).into_iter().next()?;
    let art = track.cover_uri.as_deref().and_then(yandex_cover_url);
    let metadata = ResolvedMetadata {
        url: yandex_track_url(&track),
        art_origin: if art.is_some() {
            ArtworkOrigin::Yandex
        } else {
            ArtworkOrigin::None
        },
        art,
        album: track.album_title.clone(),
        artist: if track.artist.is_empty() {
            None
        } else {
            Some(track.artist.clone())
        },
        title: None,
    };
    metadata.has_data().then_some(metadata)
}

/// Видео ID из ссылки на конкретный ролик (`watch?v=…`, `youtu.be/<id>`,
/// `music.youtube.com/watch?v=…`, `/shorts/<id>`).
pub fn youtube_id_from_url(value: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"(?i)(?:[?&]v=|youtu\.be/|/shorts/|/embed/|/live/)([a-z0-9_-]{11})(?:[&?#/]|$)")
            .expect("static youtube id regex")
    });
    pattern
        .captures(value)
        .and_then(|captured| captured.get(1))
        .map(|matched| matched.as_str().to_string())
}

/// Обложка YouTube по видео ID: `maxresdefault` с откатом на `hqdefault`
/// делает резолвер при валидации (`ArtworkCache`), здесь отдаётся один URL.
pub fn youtube_thumbnail_url(video_id: &str) -> String {
    format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
}

/// Метаданные конкретной страницы YouTube без поиска: заголовок из `og:title`
/// (или `<title>`), обложка — кадр из `i.ytimg.com`.
pub fn youtube_page_metadata(html: &str, url: &str) -> Option<ResolvedMetadata> {
    let video_id = youtube_id_from_url(url).or_else(|| youtube_video_id(html))?;
    let title = html_meta(html, "og:title")
        .or_else(|| html_meta(html, "twitter:title"))
        .filter(|value| !value.trim().is_empty());
    Some(ResolvedMetadata {
        url: Some(url.to_string()),
        art: Some(youtube_thumbnail_url(&video_id)),
        art_origin: ArtworkOrigin::YouTube,
        title,
        ..ResolvedMetadata::default()
    })
}

/// Кандидаты Яндекса для cross-provider fallback.
pub fn yandex_cross_candidates(
    json: &str,
    title: &str,
    artist: &str,
    duration_ms: u64,
) -> Vec<(ResolvedMetadata, i32)> {
    parse_yandex_tracks(json)
        .into_iter()
        .map(|track| {
            let score = external_match_score(
                title,
                artist,
                &track.title,
                &track.artist,
                duration_ms,
                track.duration_ms,
            );
            let url = track
                .album_id
                .as_deref()
                .map(|album| format!("https://music.yandex.ru/album/{album}"));
            let art = track.cover_uri.as_deref().and_then(yandex_cover_url);
            let metadata = ResolvedMetadata {
                url,
                art_origin: if art.is_some() {
                    ArtworkOrigin::Yandex
                } else {
                    ArtworkOrigin::None
                },
                art,
                album: track.album_title.clone(),
                artist: if track.artist.is_empty() {
                    None
                } else {
                    Some(track.artist)
                },
                title: None,
            };
            (metadata, score)
        })
        .collect()
}

fn apple_size_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)/\d+x\d+bb(?:-[^/]+)?\.(jpg|jpeg|png|webp)$").expect("static apple size regex")
    })
}

fn image_extension_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?i)\.(jpg|jpeg|png|webp)$").expect("static image extension regex"))
}

/// Нормализация обложки Apple: `…/100x100bb.jpg` → `…/600x600bb.jpg`.
///
/// Голый `cover.jpg` без размера отвечает 404, поэтому суффикс добавляется.
pub fn normalize_apple_artwork_url(value: &str) -> Option<String> {
    let url = value.trim();
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    if apple_size_pattern().is_match(url) {
        let replaced = apple_size_pattern().replace(url, "/600x600bb.$1").into_owned();
        return Some(replaced);
    }
    if image_extension_pattern().is_match(url) {
        return Some(format!("{url}/600x600bb.jpg"));
    }
    Some(url.to_string())
}

/// Результат iTunes Search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItunesHit {
    pub track_name: String,
    pub artist_name: String,
    pub collection_name: Option<String>,
    pub artwork_url_100: Option<String>,
    pub track_view_url: Option<String>,
    pub collection_view_url: Option<String>,
    pub track_count: u64,
    pub track_time_millis: u64,
}

/// Разбирает `itunes.apple.com/search`.
pub fn parse_itunes(json: &str) -> Vec<ItunesHit> {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    array(&value, "results")
        .iter()
        .map(|item| ItunesHit {
            track_name: text(item.get("trackName")).unwrap_or_default(),
            artist_name: text(item.get("artistName")).unwrap_or_default(),
            collection_name: text(item.get("collectionName")),
            artwork_url_100: text(item.get("artworkUrl100")),
            track_view_url: text(item.get("trackViewUrl")),
            collection_view_url: text(item.get("collectionViewUrl")),
            track_count: number(item.get("trackCount")).unwrap_or(0).max(0) as u64,
            track_time_millis: number(item.get("trackTimeMillis")).unwrap_or(0).max(0) as u64,
        })
        .collect()
}

fn itunes_metadata(hit: &ItunesHit) -> ResolvedMetadata {
    let url = if hit.track_count > 1 {
        hit.collection_view_url
            .clone()
            .or_else(|| hit.track_view_url.clone())
    } else {
        hit.track_view_url.clone()
    };
    let art = hit
        .artwork_url_100
        .as_deref()
        .and_then(normalize_apple_artwork_url);
    ResolvedMetadata {
        url,
        art_origin: if art.is_some() {
            ArtworkOrigin::Apple
        } else {
            ArtworkOrigin::None
        },
        art,
        album: hit.collection_name.clone(),
        artist: if hit.artist_name.is_empty() {
            None
        } else {
            Some(hit.artist_name.clone())
        },
        title: None,
    }
}

/// Метаданные Apple Music по строгому совпадению (title + первый токен артиста).
pub fn apple_metadata(json: &str, title: &str, artist: &str) -> Option<ResolvedMetadata> {
    let wanted_title = normalize_metadata_text(title);
    let wanted_artist = normalize_metadata_text(artist)
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string();
    let hit = parse_itunes(json).into_iter().find(|hit| {
        normalize_metadata_text(&hit.track_name) == wanted_title
            && (wanted_artist.is_empty()
                || normalize_metadata_text(&hit.artist_name).contains(&wanted_artist))
    })?;
    let metadata = itunes_metadata(&hit);
    metadata.has_data().then_some(metadata)
}

fn apple_web_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r#"(?is)href="(https://music\.apple\.com/ru/album/[^"?]+/\d+\?i=\d+)"[\s\S]{0,5000}?srcset="(https:[^"\s,]+?\.jpg)[^"\r\n]*""#,
        )
        .expect("static apple web regex")
    })
}

fn apple_album_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?i)/album/([^/]+)/").expect("static apple album regex"))
}

/// Fallback: метаданные со страницы поиска Apple Music.
pub fn parse_apple_web_search(html: &str) -> Option<ResolvedMetadata> {
    let captured = apple_web_pattern().captures(html)?;
    let url = captured.get(1)?.as_str().replace("&amp;", "&");
    let art = normalize_apple_artwork_url(captured.get(2)?.as_str())?;
    let album = apple_album_pattern()
        .captures(&url)
        .and_then(|capture| capture.get(1))
        .map(|slug| decode_percent(slug.as_str()).replace('-', " "));
    Some(ResolvedMetadata {
        url: Some(url),
        art_origin: ArtworkOrigin::Apple,
        art: Some(art),
        album,
        artist: None,
        title: None,
    })
}

/// Кандидаты iTunes для cross-provider fallback.
pub fn itunes_cross_candidates(
    json: &str,
    title: &str,
    artist: &str,
    duration_ms: u64,
) -> Vec<(ResolvedMetadata, i32)> {
    parse_itunes(json)
        .into_iter()
        .map(|hit| {
            let score = external_match_score(
                title,
                artist,
                &hit.track_name,
                &hit.artist_name,
                duration_ms,
                hit.track_time_millis,
            );
            (itunes_metadata(&hit), score)
        })
        .collect()
}

/// YouTube: URL и обложка по первому результату поиска.
pub fn youtube_metadata(html: &str, platform: Platform) -> Option<ResolvedMetadata> {
    let id = youtube_video_id(html)?;
    let base = if platform == Platform::YouTubeMusic {
        "https://music.youtube.com/watch?v="
    } else {
        "https://www.youtube.com/watch?v="
    };
    Some(ResolvedMetadata {
        url: Some(format!("{base}{id}")),
        art: Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
        art_origin: ArtworkOrigin::YouTube,
        album: None,
        artist: None,
        title: None,
    })
}

/// Метаданные страницы SoundCloud.
pub fn soundcloud_page_metadata(html: &str, source_url: &str) -> Option<ResolvedMetadata> {
    let artist = soundcloud_publisher_artist(html);
    let title = html_meta(html, "og:title");
    let art = html_meta(html, "og:image").or_else(|| html_meta(html, "twitter:image"));
    let url = html_meta(html, "og:url").or_else(|| {
        if source_url.trim().is_empty() {
            None
        } else {
            Some(source_url.to_string())
        }
    });
    if artist.is_none() && title.is_none() && art.is_none() {
        return None;
    }
    Some(ResolvedMetadata {
        url,
        art_origin: if art.is_some() {
            ArtworkOrigin::SoundCloud
        } else {
            ArtworkOrigin::None
        },
        art,
        album: None,
        artist,
        title,
    })
}

/// Поиск SoundCloud: скор 100 за точный title, 50 за вхождение, +20 за артиста.
pub fn soundcloud_search_metadata(json: &str, title: &str, artist: &str) -> Option<ResolvedMetadata> {
    let value: Value = serde_json::from_str(json).ok()?;
    let wanted_title = normalize_metadata_text(title);
    let wanted_artist = normalize_metadata_text(artist);
    let mut best: Option<(i32, ResolvedMetadata)> = None;
    for item in array(&value, "collection") {
        let candidate_title = text(item.get("title")).unwrap_or_default();
        let candidate_title_normalized = normalize_metadata_text(&candidate_title);
        if candidate_title_normalized.is_empty() {
            continue;
        }
        let mut score = if candidate_title_normalized == wanted_title {
            100
        } else if candidate_title_normalized.contains(&wanted_title)
            || wanted_title.contains(&candidate_title_normalized)
        {
            50
        } else {
            0
        };
        let publisher = item.get("publisher_metadata");
        let user = item.get("user");
        let artist_name = text(publisher.and_then(|publisher| publisher.get("artist")))
            .or_else(|| text(user.and_then(|user| user.get("username"))));
        let artists = normalize_metadata_text(&format!(
            "{} {}",
            text(publisher.and_then(|publisher| publisher.get("artist"))).unwrap_or_default(),
            text(user.and_then(|user| user.get("username"))).unwrap_or_default()
        ));
        if !wanted_artist.is_empty() && artists.contains(&wanted_artist) {
            score += 20;
        }
        let album = text(publisher.and_then(|publisher| publisher.get("album_title")))
            .or_else(|| text(item.get("display_name")));
        let art = text(item.get("artwork_url"))
            .map(|url| url.replace("-large", "-t500x500"))
            .filter(|url| !url.trim().is_empty());
        let metadata = ResolvedMetadata {
            url: text(item.get("permalink_url")),
            art_origin: if art.is_some() {
                ArtworkOrigin::SoundCloud
            } else {
                ArtworkOrigin::None
            },
            art,
            album,
            artist: artist_name,
            title: None,
        };
        if best.as_ref().is_none_or(|(current, _)| score > *current) {
            best = Some((score, metadata));
        }
    }
    best.map(|(_, metadata)| metadata)
        .filter(ResolvedMetadata::has_data)
}

/// Общие `og:*` страницы видео.
pub fn video_metadata(html: &str, page_url: &str) -> Option<ResolvedMetadata> {
    let art = html_meta(html, "og:image").or_else(|| html_meta(html, "twitter:image"));
    let title = html_meta(html, "og:title");
    let canonical = html_meta(html, "og:url").unwrap_or_else(|| page_url.to_string());
    if art.is_none() && title.is_none() {
        return None;
    }
    Some(ResolvedMetadata {
        url: Some(canonical),
        art_origin: if art.is_some() {
            ArtworkOrigin::OpenGraph
        } else {
            ArtworkOrigin::None
        },
        art,
        album: None,
        artist: None,
        title: title.filter(|title| !is_generic_video_title(title)),
    })
}

fn generic_title_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)^(?:поиск|search|кинопоиск|rutube|vk видео)").expect("static generic title regex")
    })
}

/// Заголовок поисковой страницы не должен становиться названием трека.
pub fn is_generic_video_title(title: &str) -> bool {
    generic_title_pattern().is_match(title.trim())
}

/// Лучший кандидат cross-provider с порогом 145.
///
/// Сортировка стабильная, поэтому при равных скорах побеждает первый кандидат —
/// как `sort(...)[0]` в legacy.
pub fn cross_provider_pick(candidates: Vec<(ResolvedMetadata, i32)>) -> Option<ResolvedMetadata> {
    const THRESHOLD: i32 = 145;
    let mut candidates = candidates;
    candidates.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
    let (metadata, score) = candidates.into_iter().next()?;
    (score >= THRESHOLD).then_some(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YANDEX_JSON: &str = r#"{
        "result": {"tracks": {"results": [
            {
                "id": "12345",
                "title": "VILLIAN",
                "durationMs": 194000,
                "coverUri": "avatars.yandex.net/get-music-content/1/%%",
                "artists": [{"name": "madk1d"}, {"name": "wwoowwoo"}],
                "albums": [{"id": "777", "title": "ДИНАСТИЯ", "trackCount": 1}]
            },
            {"id": "2", "title": "Other", "artists": [], "albums": []}
        ]}}
    }"#;

    const ITUNES_JSON: &str = r#"{
        "resultCount": 2,
        "results": [
            {
                "trackName": "VILLIAN",
                "artistName": "madk1d & wwoowwoo",
                "collectionName": "ДИНАСТИЯ",
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/1/100x100bb.jpg",
                "trackViewUrl": "https://music.apple.com/ru/album/villian/1?i=2",
                "collectionViewUrl": "https://music.apple.com/ru/album/dinastiya/1",
                "trackCount": 12,
                "trackTimeMillis": 194000
            },
            {
                "trackName": "Unrelated",
                "artistName": "Other",
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/2/100x100bb.jpg",
                "trackViewUrl": "https://music.apple.com/ru/album/unrelated/3?i=4",
                "trackCount": 1,
                "trackTimeMillis": 1000
            }
        ]
    }"#;

    #[test]
    fn yandex_search_is_parsed_into_track_metadata() {
        let tracks = parse_yandex_tracks(YANDEX_JSON);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "VILLIAN");
        assert_eq!(tracks[0].artist, "madk1d, wwoowwoo");
        assert_eq!(tracks[0].album_title.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(tracks[0].track_count, 1);
        assert_eq!(
            tracks[0].cover_uri.as_deref(),
            Some("avatars.yandex.net/get-music-content/1/%%")
        );

        let metadata = yandex_metadata(YANDEX_JSON).expect("metadata");
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://avatars.yandex.net/get-music-content/1/600x600")
        );
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.yandex.ru/album/777/track/12345")
        );
        assert_eq!(metadata.artist.as_deref(), Some("madk1d, wwoowwoo"));
        assert!(yandex_metadata("{}").is_none());
        assert!(yandex_metadata("not json").is_none());
    }

    #[test]
    fn yandex_cover_uri_variants_are_normalized() {
        for (input, expected) in [
            (
                "avatars.yandex.net/get-music-content/1/%%",
                "https://avatars.yandex.net/get-music-content/1/600x600",
            ),
            (
                "//avatars.yandex.net/get-music-content/1/%%",
                "https://avatars.yandex.net/get-music-content/1/600x600",
            ),
            (
                "https://avatars.yandex.net/get-music-content/1/%%",
                "https://avatars.yandex.net/get-music-content/1/600x600",
            ),
            (
                "avatars.yandex.net/get-music-content/1/300x300",
                "https://avatars.yandex.net/get-music-content/1/300x300",
            ),
            (
                "avatars.yandex.net/get-music-content/1/cover",
                "https://avatars.yandex.net/get-music-content/1/cover/600x600",
            ),
            (
                "  avatars.yandex.net/get-music-content/1/%%  ",
                "https://avatars.yandex.net/get-music-content/1/600x600",
            ),
        ] {
            assert_eq!(yandex_cover_url(input).as_deref(), Some(expected), "{input}");
        }
        assert!(yandex_cover_url("").is_none());
        assert!(yandex_cover_url("   ").is_none());
    }

    #[test]
    fn yandex_album_url_is_used_for_albums() {
        let json = r#"{"result":{"tracks":{"results":[{"id":"1","title":"A","artists":[],"albums":[{"id":"9","trackCount":10}]}]}}}"#;
        let track = parse_yandex_tracks(json).remove(0);
        assert_eq!(
            yandex_track_url(&track).as_deref(),
            Some("https://music.yandex.ru/album/9")
        );
    }

    #[test]
    fn apple_artwork_urls_are_normalized() {
        assert_eq!(
            normalize_apple_artwork_url("https://is1-ssl.mzstatic.com/image/thumb/1/100x100bb.jpg")
                .as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/1/600x600bb.jpg")
        );
        assert_eq!(
            normalize_apple_artwork_url("https://is1-ssl.mzstatic.com/image/thumb/1/cover.jpg").as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/1/cover.jpg/600x600bb.jpg")
        );
        assert_eq!(
            normalize_apple_artwork_url("https://example.com/image").as_deref(),
            Some("https://example.com/image")
        );
        assert_eq!(normalize_apple_artwork_url("not a url"), None);
    }

    #[test]
    fn apple_metadata_uses_strict_title_and_artist_match() {
        let metadata = apple_metadata(ITUNES_JSON, "VILLIAN", "madk1d").expect("metadata");
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/1/600x600bb.jpg")
        );
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.apple.com/ru/album/dinastiya/1")
        );
        assert!(apple_metadata(ITUNES_JSON, "VILLIAN", "unknown").is_none());
        assert!(apple_metadata(ITUNES_JSON, "Missing", "madk1d").is_none());
    }

    #[test]
    fn apple_web_search_fallback_is_parsed() {
        let html = r#"<a href="https://music.apple.com/ru/album/%D0%94%D0%98%D0%9D%D0%90%D0%A1%D0%A2%D0%98%D0%AF/1?i=2">
            <img srcset="https://is1-ssl.mzstatic.com/image/thumb/1/100x100bb.jpg 1x"></a>"#;
        let metadata = parse_apple_web_search(html).expect("metadata");
        assert!(metadata.art.is_some());
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://music.apple.com/ru/album/%D0%94%D0%98%D0%9D%D0%90%D0%A1%D0%A2%D0%98%D0%AF/1?i=2")
        );
        assert!(parse_apple_web_search("<html>").is_none());
    }

    #[test]
    fn youtube_metadata_builds_watch_and_art_urls() {
        let html = r#"{"videoRenderer":{"videoId":"dQw4w9WgXcQ"}}"#;
        let music = youtube_metadata(html, Platform::YouTubeMusic).expect("music");
        assert_eq!(
            music.url.as_deref(),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(
            music.art.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
        let video = youtube_metadata(html, Platform::YouTube).expect("video");
        assert_eq!(
            video.url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert!(youtube_metadata("<html>", Platform::YouTube).is_none());
    }

    #[test]
    fn youtube_page_metadata_uses_video_id_from_url_and_og_title() {
        assert_eq!(
            youtube_id_from_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=x").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            youtube_id_from_url("https://youtu.be/dQw4w9WgXcQ?t=10").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            youtube_id_from_url("https://www.youtube.com/shorts/abcdefghijk").as_deref(),
            Some("abcdefghijk")
        );
        assert_eq!(youtube_id_from_url("https://www.youtube.com/"), None);
        assert_eq!(
            youtube_thumbnail_url("dQw4w9WgXcQ"),
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"
        );

        let html = r#"<head>
            <meta property="og:title" content="Тестовый клип - YouTube">
            <meta property="og:image" content="https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg">
            </head>"#;
        let metadata =
            youtube_page_metadata(html, "https://www.youtube.com/watch?v=dQw4w9WgXcQ").expect("page");
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
        assert_eq!(metadata.art_origin, ArtworkOrigin::YouTube);
        assert_eq!(metadata.title.as_deref(), Some("Тестовый клип - YouTube"));
        assert!(youtube_page_metadata("<html></html>", "https://www.youtube.com/feed").is_none());
    }

    const SOUNDCLOUD_PAGE: &str = r#"{
        "publisher_metadata": {"id": 1, "artist": "madk1d"},
        "og": ""
    }"#;

    #[test]
    fn soundcloud_page_metadata_combines_og_and_publisher_fields() {
        let html = format!(
            r#"<html><head>
            <meta property="og:title" content="VILLIAN by madk1d">
            <meta property="og:image" content="https://i1.sndcdn.com/artworks-1-large.jpg">
            <meta property="og:url" content="https://soundcloud.com/wwoowwoo/villian">
            </head><body><script>{SOUNDCLOUD_PAGE}</script></body></html>"#
        );
        let metadata = soundcloud_page_metadata(&html, "").expect("metadata");
        assert_eq!(metadata.artist.as_deref(), Some("madk1d"));
        assert_eq!(metadata.title.as_deref(), Some("VILLIAN by madk1d"));
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://i1.sndcdn.com/artworks-1-large.jpg")
        );
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://soundcloud.com/wwoowwoo/villian")
        );
        assert!(soundcloud_page_metadata("<html></html>", "").is_none());
    }

    #[test]
    fn soundcloud_search_scores_title_and_artist() {
        let json = r#"{"collection":[
            {"title":"VILLIAN","publisher_metadata":{"artist":"madk1d","album_title":"ДИНАСТИЯ"},"artwork_url":"https://i1.sndcdn.com/a-large.jpg","permalink_url":"https://soundcloud.com/x/villian","user":{"username":"x"}},
            {"title":"Other","publisher_metadata":{"artist":"nobody"},"user":{"username":"y"}}
        ]}"#;
        let metadata = soundcloud_search_metadata(json, "VILLIAN", "wwoowwoo").expect("metadata");
        assert_eq!(metadata.album.as_deref(), Some("ДИНАСТИЯ"));
        assert_eq!(
            metadata.art.as_deref(),
            Some("https://i1.sndcdn.com/a-t500x500.jpg")
        );
        assert_eq!(metadata.artist.as_deref(), Some("madk1d"));
        assert_eq!(metadata.url.as_deref(), Some("https://soundcloud.com/x/villian"));
        assert!(soundcloud_search_metadata("{}", "Song", "").is_none());
    }

    #[test]
    fn video_pages_use_open_graph_and_drop_search_titles() {
        let html = r#"<head>
            <meta property="og:title" content="Коп-звезда (2026) смотреть сериал онлайн">
            <meta property="og:image" content="https://avatars.mds.yandex.net/kp.jpg">
            <meta property="og:url" content="https://www.kinopoisk.ru/series/123/">
        </head>"#;
        let metadata =
            video_metadata(html, "https://www.kinopoisk.ru/index.php?kp_query=x").expect("metadata");
        assert_eq!(
            metadata.title.as_deref(),
            Some("Коп-звезда (2026) смотреть сериал онлайн")
        );
        assert_eq!(
            metadata.url.as_deref(),
            Some("https://www.kinopoisk.ru/series/123/")
        );

        let search_page = r#"<meta property="og:title" content="Поиск — Rutube"><meta property="og:image" content="https://rutube.ru/logo.png">"#;
        let metadata = video_metadata(search_page, "https://rutube.ru/search/?query=x").expect("metadata");
        assert_eq!(metadata.title, None);
    }

    #[test]
    fn generic_video_titles_are_recognized() {
        for title in [
            "Поиск",
            "search results",
            "Кинопоиск — поиск",
            "Rutube",
            "VK видео",
        ] {
            assert!(is_generic_video_title(title), "{title}");
        }
        assert!(!is_generic_video_title("Коп-звезда (2026)"));
    }

    #[test]
    fn cross_provider_respects_threshold_and_keeps_best() {
        let low = ResolvedMetadata {
            art: Some("https://low".to_string()),
            ..ResolvedMetadata::default()
        };
        let high = ResolvedMetadata {
            art: Some("https://high".to_string()),
            ..ResolvedMetadata::default()
        };
        assert_eq!(
            cross_provider_pick(vec![(low.clone(), 100), (high.clone(), 200)])
                .and_then(|metadata| metadata.art),
            Some("https://high".to_string())
        );
        assert!(cross_provider_pick(vec![(low, 100)]).is_none());
        assert!(cross_provider_pick(Vec::new()).is_none());
    }

    #[test]
    fn cross_candidates_are_scored_from_catalog_json() {
        let itunes = itunes_cross_candidates(ITUNES_JSON, "VILLIAN", "madk1d", 194_000);
        assert_eq!(itunes.len(), 2);
        assert!(itunes[0].1 >= 145);
        let yandex = yandex_cross_candidates(YANDEX_JSON, "VILLIAN", "madk1d", 194_000);
        assert!(yandex[0].1 >= 145);
        assert_eq!(
            yandex[0].0.url.as_deref(),
            Some("https://music.yandex.ru/album/777")
        );
    }

    #[test]
    fn overlay_keeps_existing_values_when_new_ones_are_absent() {
        let base = ResolvedMetadata {
            url: Some("https://base".to_string()),
            album: Some("Album".to_string()),
            ..ResolvedMetadata::default()
        };
        let merged = base.clone().overlay(ResolvedMetadata {
            art: Some("https://art".to_string()),
            ..ResolvedMetadata::default()
        });
        assert_eq!(merged.url.as_deref(), Some("https://base"));
        assert_eq!(merged.album.as_deref(), Some("Album"));
        assert_eq!(merged.art.as_deref(), Some("https://art"));
        assert!(!ResolvedMetadata::default().has_data());
    }
}
