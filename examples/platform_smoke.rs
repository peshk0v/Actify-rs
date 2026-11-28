//! Smoke-тест резолверов метаданных на реальных треках.
//!
//! Требует сети. Не является частью `cargo test`: провайдеры могут быть
//! недоступны из конкретной сети, поэтому печатается сводка, а не паника.
//!
//! ```text
//! cargo run --release --example platform_smoke
//! ```

use std::time::Instant;

use actify_rs::metadata::MetadataResolver;
use actify_rs::model::Track;
use actify_rs::platform::Platform;

fn track(platform: Platform, title: &str, artist: &str, url: Option<&str>) -> Track {
    Track {
        title: title.to_string(),
        artist: artist.to_string(),
        album: None,
        platform,
        kind: platform.kind(),
        source: "smoke".to_string(),
        source_group: None,
        session_key: format!("smoke-{}-{title}", platform.key()),
        source_url: url.map(str::to_string),
        site: None,
        source_context: None,
        artwork_url: None,
        position_ms: 30_000,
        duration_ms: 194_000,
        paused: false,
        foreground: true,
        live: platform.is_live(),
    }
}

fn main() {
    let cases = [
        (
            Platform::Yandex,
            "ДИНАСТИЯ",
            "madk1d",
            Some("https://music.yandex.ru/album/1/track/2"),
        ),
        (
            Platform::Apple,
            "Blinding Lights",
            "The Weeknd",
            Some("https://music.apple.com/ru/album/blinding-lights/1499378108?i=1499378615"),
        ),
        (Platform::YouTubeMusic, "Luther", "Kendrick Lamar", None),
        (Platform::YouTube, "Never Gonna Give You Up", "Rick Astley", None),
        (
            Platform::SoundCloud,
            "VILLIAN",
            "madk1d",
            Some("https://soundcloud.com/wwoowwoo/villian"),
        ),
        (Platform::VkVideo, "Чистота понимания", "", None),
        (Platform::Rutube, "Чистота понимания LIVE", "", None),
        (Platform::Twitch, "Stream", "grp", None),
        (Platform::Kick, "xQc Stream - Watch Live on Kick", "", None),
        (Platform::Kinopoisk, "Коп-звезда", "", None),
    ];

    let mut resolver = MetadataResolver::new();
    let mut resolved_art = 0;
    let mut resolved_url = 0;
    for (platform, title, artist, url) in cases {
        let item = track(platform, title, artist, url);
        let started = Instant::now();
        let metadata = resolver.resolve_blocking(&item, Instant::now());
        if metadata.art.is_some() {
            resolved_art += 1;
        }
        if metadata.url.is_some() {
            resolved_url += 1;
        }
        println!(
            "{:<14} art={:<3} album={:<28} url={} ({} мс)",
            platform.key(),
            if metadata.art.is_some() { "да" } else { "нет" },
            metadata.album.unwrap_or_else(|| "—".to_string()),
            metadata.url.unwrap_or_else(|| "—".to_string()),
            started.elapsed().as_millis(),
        );
    }
    println!(
        "Итого: {resolved_art}/10 обложек, {resolved_url}/10 ссылок, кэш={}",
        resolver.cache_len()
    );
}
