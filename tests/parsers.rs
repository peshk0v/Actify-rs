//! Property/fuzz-тесты парсеров: кириллица, эмодзи, длинные строки, мусор.
//!
//! Полноценный cargo-fuzz здесь не нужен: парсеры чистые, поэтому
//! детерминированный генератор строк плюс обрезанный JSON покрывают основные
//! риски паник и нарушения инвариантов без внешних сервисов.

use actify_rs::detect::{extract_url, normalize_browser_url, normalize_metadata_text, platform_from_source};
use actify_rs::metadata::providers::{
    apple_metadata, normalize_apple_artwork_url, parse_itunes, parse_yandex_tracks, soundcloud_page_metadata,
    soundcloud_search_metadata, video_metadata, yandex_cover_url, yandex_metadata,
};
use actify_rs::platform::Platform;

const YANDEX_JSON: &str = r#"{
    "result": {"tracks": {"results": [
        {"id":"1","title":"ДИНАСТИЯ","durationMs":194000,
         "coverUri":"avatars.yandex.net/get-music-content/1/%%",
         "artists":[{"name":"madk1d"}],
         "albums":[{"id":"7","title":"ДИНАСТИЯ","trackCount":1}]}
    ]}}
}"#;

fn corpus() -> Vec<String> {
    let mut values = vec![
        String::new(),
        "   ".to_string(),
        "Яндекс Музыка — ДИНАСТИЯ".to_string(),
        "🎵🎶 emoji — трек".to_string(),
        "track\0with\0nul".to_string(),
        "https://music.yandex.ru/album/1/track/2?utm_source=x".to_string(),
        "https://example.com/\"quoted\"".to_string(),
        "((((((((((".to_string(),
        "𠜎𠜱𠝹𠱓".to_string(),
        "Kick - Watch Live on Kick 👀".to_string(),
        "https://avatars.yandex.net/get-music-content/1/%%?x=🎵".to_string(),
        "a".repeat(20_000),
        "д".repeat(20_000),
        "Ж".repeat(5_000) + &"🎧".repeat(1_000),
    ];
    values.push("[".repeat(4_000));
    values.push("},".repeat(4_000));
    values
}

fn assert_metadata_normalization_invariants(value: &str) {
    let normalized = normalize_metadata_text(value);
    assert_eq!(
        normalize_metadata_text(&normalized),
        normalized,
        "normalization must be idempotent for {value:?}"
    );
    assert!(
        normalized
            .chars()
            .all(|character| character.is_alphanumeric() || character == ' '),
        "unexpected characters for {value:?}: {normalized:?}"
    );
    assert!(!normalized.starts_with(' '));
    assert!(!normalized.ends_with(' '));
}

#[test]
fn normalization_handles_cyrillic_emoji_and_long_strings() {
    for value in corpus() {
        assert_metadata_normalization_invariants(&value);
    }
    assert_eq!(normalize_metadata_text("🎵🎶"), "");
    assert_eq!(
        normalize_metadata_text("  ДИНАСТИЯ   madk1d  "),
        "династия madk1d"
    );
    let long = normalize_metadata_text(&"Ж".repeat(50_000));
    assert_eq!(long.chars().count(), 50_000);
}

#[test]
fn url_extraction_and_normalization_never_return_other_schemes() {
    for value in corpus() {
        if let Some(url) = extract_url(&value) {
            let lower = url.to_ascii_lowercase();
            assert!(
                lower.starts_with("http://") || lower.starts_with("https://"),
                "{url} from {value:?}"
            );
            assert!(!url.ends_with([')', ']', '}', '"', '\'']), "{url}");
            assert!(!url.chars().any(char::is_whitespace), "{url}");
        }
        if let Some(url) = normalize_browser_url(&value) {
            let lower = url.to_ascii_lowercase();
            assert!(
                lower.starts_with("http://") || lower.starts_with("https://"),
                "{url} from {value:?}"
            );
            assert!(url::Url::parse(&url).is_ok(), "{url}");
        }
    }
}

#[test]
fn desktop_yandex_detection_is_stable_for_arbitrary_titles() {
    for value in corpus() {
        assert_eq!(
            platform_from_source("YandexMusic", &value),
            Some(Platform::Yandex),
            "title={value:?}"
        );
        // Обычный Chrome не должен паниковать ни на одном входе.
        let _ = platform_from_source("chrome.exe", &value);
        let _ = platform_from_source("", &value);
    }
}

#[test]
fn yandex_cover_urls_are_always_https() {
    for value in corpus() {
        if let Some(url) = yandex_cover_url(&value) {
            assert!(url.starts_with("https://"), "{url} from {value:?}");
            assert!(!url.contains("%%"), "{url} from {value:?}");
        }
    }
}

#[test]
fn json_parsers_survive_truncation_and_garbage() {
    // Обрезка по границам символов: serde не должен паниковать.
    for (index, _) in YANDEX_JSON.char_indices() {
        let truncated = &YANDEX_JSON[..index];
        assert!(parse_yandex_tracks(truncated).len() <= 2);
        assert!(
            yandex_metadata(truncated)
                .map(|meta| meta.has_data())
                .unwrap_or(true)
        );
        let _ = parse_itunes(truncated);
    }
    for value in corpus() {
        let _ = parse_yandex_tracks(&value);
        let _ = parse_itunes(&value);
        let _ = yandex_metadata(&value);
        let _ = apple_metadata(&value, "ДИНАСТИЯ", "madk1d");
        let _ = soundcloud_search_metadata(&value, "ДИНАСТИЯ", "madk1d");
        let _ = soundcloud_page_metadata(&value, "https://soundcloud.com/x/y");
        let _ = video_metadata(&value, "https://example.com/page");
        let _ = normalize_apple_artwork_url(&value);
    }
}

#[test]
fn random_mixed_inputs_do_not_break_parsers() {
    const CHARSET: &[char] = &[
        'a', 'Z', '0', ' ', '\t', '\n', '<', '>', '&', '"', '\'', '/', ':', '.', '?', '=', '%', '#', '(',
        ')', '[', ']', '{', '}', 'д', 'Я', 'ё', '—', '🎵', '🎧', '𠜎',
    ];
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..600 {
        let length = (next() % 220) as usize;
        let value: String = (0..length)
            .map(|_| CHARSET[(next() % CHARSET.len() as u64) as usize])
            .collect();
        assert_metadata_normalization_invariants(&value);
        let _ = extract_url(&value);
        let _ = normalize_browser_url(&value);
        let _ = platform_from_source("YandexMusic", &value);
        let _ = platform_from_source("chrome.exe", &value);
        let _ = yandex_cover_url(&value);
        let _ = parse_yandex_tracks(&value);
        let _ = parse_itunes(&value);
        let _ = yandex_metadata(&value);
        let _ = apple_metadata(&value, &value, &value);
        let _ = soundcloud_search_metadata(&value, &value, &value);
        let _ = video_metadata(&value, &value);
    }
}
