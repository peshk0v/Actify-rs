//! Разбор HTML: `og:*`, встроенные JSON-фрагменты, картинки Bing.

use std::sync::OnceLock;

use regex::Regex;

/// Декодирует минимальный набор HTML-сущностей (legacy `decodeHtml`).
pub fn decode_html(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn meta_patterns(property: &str) -> (&'static Regex, &'static Regex) {
    // Свойств немного (`og:image`, `og:title`, …), поэтому компилируем их один
    // раз и держим в кэше: иначе каждый разбор страницы утекал бы память.
    static CACHE: std::sync::Mutex<Vec<(String, &'static Regex, &'static Regex)>> =
        std::sync::Mutex::new(Vec::new());
    if let Ok(cache) = CACHE.lock() {
        if let Some((_, first, second)) = cache.iter().find(|(key, _, _)| key == property) {
            return (first, second);
        }
    }
    let escaped = regex::escape(property);
    let first: &'static Regex = Box::leak(Box::new(
        Regex::new(&format!(
            r#"(?i)<meta[^>]+(?:property|name)=["']{escaped}["'][^>]+content=["']([^"']+)["']"#
        ))
        .expect("static meta regex"),
    ));
    let second: &'static Regex = Box::leak(Box::new(
        Regex::new(&format!(
            r#"(?i)<meta[^>]+content=["']([^"']+)["'][^>]+(?:property|name)=["']{escaped}["']"#
        ))
        .expect("static meta regex"),
    ));
    if let Ok(mut cache) = CACHE.lock() {
        cache.push((property.to_string(), first, second));
    }
    (first, second)
}

/// Содержимое `<meta property="…" content="…">` в любом порядке атрибутов.
pub fn html_meta(html: &str, property: &str) -> Option<String> {
    let (first, second) = meta_patterns(property);
    let captured = first
        .captures(html)
        .or_else(|| second.captures(html))?
        .get(1)?
        .as_str();
    Some(decode_html(captured))
}

/// `videoId` первого результата поиска YouTube.
pub fn youtube_video_id(html: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r#""videoRenderer":\{"videoId":"([^"]+)""#).expect("static youtube regex")
    });
    pattern
        .captures(html)?
        .get(1)
        .map(|value| value.as_str().to_string())
}

/// Исполнитель из `publisher_metadata` страницы SoundCloud.
pub fn soundcloud_publisher_artist(html: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r#"(?i)"publisher_metadata"\s*:\s*\{[\s\S]{0,700}?"artist"\s*:\s*"([^"]+)""#)
            .expect("static soundcloud regex")
    });
    pattern
        .captures(html)?
        .get(1)
        .map(|value| decode_html(value.as_str()))
}

/// Первая ссылка на видео Rutube со страницы поиска.
pub fn rutube_video_path(html: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN
        .get_or_init(|| Regex::new(r#"(?i)href=["'](/video/[a-z0-9]+/)["']"#).expect("static rutube regex"));
    pattern
        .captures(html)?
        .get(1)
        .map(|value| value.as_str().to_string())
}

/// `<script src>` страницы SoundCloud (последние 20, как в legacy).
pub fn script_sources(html: &str, base: &str) -> Vec<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r#"(?i)<script[^>]+src="([^"]+)""#).expect("static script regex"));
    let base = url::Url::parse(base).ok();
    let mut sources: Vec<String> = pattern
        .captures_iter(html)
        .filter_map(|capture| capture.get(1))
        .map(|value| value.as_str().to_string())
        .map(|value| match &base {
            Some(base) => base.join(&value).map(|url| url.to_string()).unwrap_or(value),
            None => value,
        })
        .collect();
    let skip = sources.len().saturating_sub(20);
    sources.drain(..skip);
    sources
}

/// `client_id` SoundCloud из текста скрипта.
pub fn soundcloud_client_id(script: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r"(?i)client[_-]?id[^A-Za-z0-9_-]{0,10}([A-Za-z0-9_-]{20,})")
            .expect("static client id regex")
    });
    pattern
        .captures(script)?
        .get(1)
        .map(|value| value.as_str().to_string())
}

pub fn decode_percent(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                decoded.push(byte);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// `murl`-ссылки из выдачи Bing Images (уникальные, до 16).
pub fn bing_image_urls(html: &str) -> Vec<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r#"(?i)"murl":"([^"]+)""#).expect("static bing regex"));
    let mut urls: Vec<String> = Vec::new();
    for capture in pattern.captures_iter(html) {
        let Some(value) = capture.get(1) else {
            continue;
        };
        let unescaped = value.as_str().replace("\\/", "/");
        let url = decode_percent(&unescaped);
        if (url.starts_with("http://") || url.starts_with("https://")) && !urls.contains(&url) {
            urls.push(url);
        }
        if urls.len() >= 16 {
            break;
        }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"
        <html><head>
        <meta property="og:title" content="Never Gonna Give You Up">
        <meta content="https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg" property="og:image">
        <meta name="twitter:image" content="https://example.com/twitter.jpg">
        <meta property="og:url" content="https://www.youtube.com/watch?v=dQw4w9WgXcQ">
        </head></html>
    "#;

    #[test]
    fn meta_tags_are_found_in_both_attribute_orders() {
        assert_eq!(
            html_meta(PAGE, "og:title").as_deref(),
            Some("Never Gonna Give You Up")
        );
        assert_eq!(
            html_meta(PAGE, "og:image").as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
        assert_eq!(
            html_meta(PAGE, "twitter:image").as_deref(),
            Some("https://example.com/twitter.jpg")
        );
        assert_eq!(html_meta(PAGE, "og:description"), None);
    }

    #[test]
    fn html_entities_are_decoded() {
        assert_eq!(
            decode_html("Rock &amp; Roll &quot;live&quot; &#39;99&#39; &lt;3"),
            "Rock & Roll \"live\" '99' <3"
        );
        let page = r#"<meta property="og:title" content="A &amp; B">"#;
        assert_eq!(html_meta(page, "og:title").as_deref(), Some("A & B"));
    }

    #[test]
    fn youtube_video_id_is_extracted_from_search_html() {
        let html = r#"{"videoRenderer":{"videoId":"abc123XYZ","thumbnail":{}}}"#;
        assert_eq!(youtube_video_id(html).as_deref(), Some("abc123XYZ"));
        assert_eq!(youtube_video_id("<html></html>"), None);
    }

    #[test]
    fn soundcloud_publisher_artist_is_extracted() {
        let html = r#"{"publisher_metadata":{"id":1,"artist":"madk1d"},"title":"VILLIAN"}"#;
        assert_eq!(soundcloud_publisher_artist(html).as_deref(), Some("madk1d"));
        assert_eq!(soundcloud_publisher_artist("{}"), None);
    }

    #[test]
    fn rutube_search_exposes_first_video_path() {
        let html = r#"<a href="/video/abc123/" class="video">Watch</a><a href="/video/def456/">"#;
        assert_eq!(rutube_video_path(html).as_deref(), Some("/video/abc123/"));
        assert_eq!(rutube_video_path("<html>"), None);
    }

    #[test]
    fn script_sources_resolve_relative_urls_and_keep_last_twenty() {
        let html =
            r#"<script src="https://a.example/one.js"></script><script src="/assets/two.js"></script>"#;
        let sources = script_sources(html, "https://soundcloud.com");
        assert_eq!(
            sources,
            vec![
                "https://a.example/one.js".to_string(),
                "https://soundcloud.com/assets/two.js".to_string()
            ]
        );
    }

    #[test]
    fn client_id_is_extracted_from_script_text() {
        let script = r#"var a = {client_id: "AbCdEfGhIjKlMnOpQrStUvWx"};"#;
        assert_eq!(
            soundcloud_client_id(script).as_deref(),
            Some("AbCdEfGhIjKlMnOpQrStUvWx")
        );
        assert_eq!(soundcloud_client_id("var a = 1;"), None);
    }

    #[test]
    fn bing_image_urls_are_unescaped_deduplicated_and_safe() {
        let html = r#"
            {"murl":"https:\/\/img.example\/a.jpg"}
            {"murl":"https:\/\/img.example\/a.jpg"}
            {"murl":"https:\/\/img.example\/b%20c.png"}
            {"murl":"javascript:alert(1)"}
        "#;
        assert_eq!(
            bing_image_urls(html),
            vec![
                "https://img.example/a.jpg".to_string(),
                "https://img.example/b c.png".to_string()
            ]
        );
    }
}
