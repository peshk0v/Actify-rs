//! Chromium DevTools Protocol: чтение медиа из вкладок с отладочным портом.
//!
//! Константы и порядок действий повторяют legacy `BrowserCdp.cs`: порты
//! 9222–9240, HTTP-таймаут 350 мс, кэш портов 10 с, кэш контекстов 600 мс,
//! WebSocket-таймаут 450 мс, не более 24 целей и одна команда `Runtime.evaluate`
//! на вкладку. CDP работает только если Chromium запущен с
//! `--remote-debugging-port`; флагов запуска приложение не добавляет.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

/// Первый порт диапазона отладки Chromium.
pub const PORT_START: u16 = 9222;
/// Последний порт диапазона.
pub const PORT_END: u16 = 9240;
/// Порты, которые проверяются на `/json/version`.
pub const PORTS: [u16; 19] = [
    9222, 9223, 9224, 9225, 9226, 9227, 9228, 9229, 9230, 9231, 9232, 9233, 9234, 9235, 9236, 9237, 9238,
    9239, 9240,
];
/// Максимум целей (`type == "page"`), которые опрашиваются.
pub const MAX_TARGETS: usize = 24;
/// HTTP-таймаут `/json/version` и `/json/list`.
pub const HTTP_TIMEOUT: Duration = Duration::from_millis(350);
/// Кэш найденных портов.
pub const PORTS_TTL: Duration = Duration::from_secs(10);
/// Кэш медиа-контекстов.
pub const CONTEXTS_TTL: Duration = Duration::from_millis(600);
/// Таймаут WebSocket-сессии на одну вкладку.
pub const WS_TIMEOUT: Duration = Duration::from_millis(450);
/// Минимальный скор, чтобы считать вкладку совпадением.
pub const MIN_CONTEXT_SCORE: i32 = 45;

/// JS-выражение, которое выполняется в каждой вкладке.
pub const EVALUATE_EXPRESSION: &str = "(() => { const media = [...document.querySelectorAll('audio,video')]; const active = media.filter(x => !x.paused && x.readyState > 0); const current = active[0] || media.find(x => x.currentTime > 0) || null; const metadata = navigator.mediaSession && navigator.mediaSession.metadata; return { title: (metadata && metadata.title) || document.title || '', artist: (metadata && metadata.artist) || '', album: (metadata && metadata.album) || '', playing: active.length > 0, paused: current ? !!current.paused : true, positionMs: current ? Math.round((current.currentTime || 0) * 1000) : 0, durationMs: current && Number.isFinite(current.duration) ? Math.round(current.duration * 1000) : 0, visible: document.visibilityState === 'visible', focused: document.hasFocus() }; })()";

static COMMAND_ID: AtomicU32 = AtomicU32::new(0);

/// Медиа-контекст вкладки, полученный через CDP.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CdpMediaContext {
    pub url: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub paused: bool,
    pub visible: bool,
    pub focused: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub score: i32,
}

impl CdpMediaContext {
    /// Вкладка содержит медиа (legacy-фильтр).
    pub fn is_active(&self) -> bool {
        self.playing || self.position_ms > 0 || self.duration_ms > 0
    }
}

/// Цель из `/json/list`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct CdpTarget {
    #[serde(rename = "type")]
    pub target_type: Option<String>,
    pub url: Option<String>,
    pub title: Option<String>,
    #[serde(rename = "webSocketDebuggerUrl")]
    pub web_socket_debugger_url: Option<String>,
}

/// Оставляет только страницы с WebSocket-адресом, не более [`MAX_TARGETS`].
pub fn page_targets(targets: &[CdpTarget]) -> Vec<CdpTarget> {
    targets
        .iter()
        .filter(|target| {
            target.target_type.as_deref() == Some("page")
                && target
                    .web_socket_debugger_url
                    .as_deref()
                    .is_some_and(|url| !url.trim().is_empty())
        })
        .take(MAX_TARGETS)
        .cloned()
        .collect()
}

/// Скоринг соответствия вкладки треку (`BrowserCdp.TrackScore`): только
/// прямые вхождения, без токенов.
pub fn track_score(window_title: &str, title: &str, artist: &str, album: &str) -> i32 {
    let value = window_title.trim();
    if value.is_empty() {
        return 0;
    }
    let lower = value.to_lowercase();
    let mut score = 0;
    for (candidate, weight) in [(title, 100), (artist, 45), (album, 45)] {
        let normalized = candidate.trim().to_lowercase();
        if normalized.chars().count() >= 3 && lower.contains(&normalized) {
            score += weight;
        }
    }
    score
}

/// Лучшее совпадение среди контекстов (`BrowserCdp.BestMatch`).
pub fn best_match(
    contexts: &[CdpMediaContext],
    title: &str,
    artist: &str,
    album: &str,
) -> Option<CdpMediaContext> {
    let mut best: Option<CdpMediaContext> = None;
    for context in contexts {
        let mut score = track_score(&context.title, title, artist, album);
        if !context.artist.trim().is_empty() {
            score += track_score(&context.artist, artist, "", "");
        }
        if context.playing {
            score += 50;
        }
        if context.visible {
            score += 25;
        }
        if context.focused {
            score += 100;
        }
        if score < MIN_CONTEXT_SCORE {
            continue;
        }
        if best.as_ref().is_none_or(|current| score > current.score) {
            best = Some(CdpMediaContext {
                score,
                ..context.clone()
            });
        }
    }
    best
}

/// Кэш портов и контекстов. Живёт рядом с поллером, а не в глобальном static.
#[derive(Debug, Default)]
pub struct CdpCache {
    ports: Vec<u16>,
    ports_at: Option<Instant>,
    contexts: Vec<CdpMediaContext>,
    contexts_at: Option<Instant>,
}

impl CdpCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ports(&self, now: Instant) -> Option<Vec<u16>> {
        let at = self.ports_at?;
        (now.saturating_duration_since(at) < PORTS_TTL).then(|| self.ports.clone())
    }

    pub fn store_ports(&mut self, ports: Vec<u16>, now: Instant) {
        self.ports = ports;
        self.ports_at = Some(now);
    }

    pub fn contexts(&self, now: Instant) -> Option<Vec<CdpMediaContext>> {
        let at = self.contexts_at?;
        (now.saturating_duration_since(at) < CONTEXTS_TTL).then(|| self.contexts.clone())
    }

    pub fn store_contexts(&mut self, contexts: Vec<CdpMediaContext>, now: Instant) {
        self.contexts = contexts;
        self.contexts_at = Some(now);
    }
}

#[derive(Debug, Deserialize)]
struct Envelope {
    result: Option<EvaluateResult>,
}

#[derive(Debug, Deserialize)]
struct EvaluateResult {
    result: Option<RemoteObject>,
}

#[derive(Debug, Deserialize)]
struct RemoteObject {
    value: Option<EvaluateValue>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvaluateValue {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    playing: Option<bool>,
    position_ms: Option<i64>,
    duration_ms: Option<i64>,
    visible: Option<bool>,
    focused: Option<bool>,
}

/// Разбирает ответ `Runtime.evaluate`. Вынесено отдельно, чтобы проверять
/// поведение без сети.
pub fn parse_evaluate_response(response: &str, target: &CdpTarget) -> Option<CdpMediaContext> {
    let envelope: Envelope = serde_json::from_str(response).ok()?;
    let value = envelope.result?.result?.value?;
    let playing = value.playing.unwrap_or(false);
    let title = value
        .title
        .filter(|title| !title.is_empty())
        .or_else(|| target.title.clone())
        .unwrap_or_default();
    Some(CdpMediaContext {
        url: target.url.clone().unwrap_or_default(),
        title,
        artist: value.artist.unwrap_or_default(),
        album: value.album.unwrap_or_default(),
        playing,
        paused: !playing,
        visible: value.visible.unwrap_or(false),
        focused: value.focused.unwrap_or(false),
        position_ms: value.position_ms.unwrap_or(0),
        duration_ms: value.duration_ms.unwrap_or(0),
        score: 0,
    })
}

fn http_client() -> Option<reqwest::Client> {
    reqwest::Client::builder().timeout(HTTP_TIMEOUT).build().ok()
}

async fn probe_port(client: &reqwest::Client, port: u16) -> Option<u16> {
    let response = client
        .get(format!("http://127.0.0.1:{port}/json/version"))
        .timeout(HTTP_TIMEOUT)
        .send()
        .await
        .ok()?;
    response.status().is_success().then_some(port)
}

async fn fetch_targets(client: &reqwest::Client, port: u16) -> Vec<CdpTarget> {
    let Ok(response) = client
        .get(format!("http://127.0.0.1:{port}/json/list"))
        .timeout(HTTP_TIMEOUT)
        .send()
        .await
    else {
        return Vec::new();
    };
    response.json::<Vec<CdpTarget>>().await.unwrap_or_default()
}

async fn read_target(target: &CdpTarget) -> Option<CdpMediaContext> {
    let url = target.web_socket_debugger_url.as_deref()?;
    let session = async {
        let (mut socket, _) = tokio_tungstenite::connect_async(url).await.ok()?;
        let id = COMMAND_ID.fetch_add(1, Ordering::Relaxed) + 1;
        let command = json!({
            "id": id,
            "method": "Runtime.evaluate",
            "params": {
                "expression": EVALUATE_EXPRESSION,
                "returnByValue": true,
                "awaitPromise": true,
            },
        });
        socket
            .send(Message::Text(command.to_string().into()))
            .await
            .ok()?;
        let message = socket.next().await?.ok()?;
        let Message::Text(text) = message else {
            return None;
        };
        parse_evaluate_response(text.as_str(), target)
    };
    tokio::time::timeout(WS_TIMEOUT, session).await.ok().flatten()
}

/// Один проход по всем портам, целям и вкладкам.
pub async fn collect() -> Vec<CdpMediaContext> {
    let Some(client) = http_client() else {
        return Vec::new();
    };
    let ports: Vec<u16> = join_all(PORTS.iter().map(|port| probe_port(&client, *port)))
        .await
        .into_iter()
        .flatten()
        .collect();
    if ports.is_empty() {
        return Vec::new();
    }
    let targets: Vec<CdpTarget> = join_all(ports.iter().map(|port| fetch_targets(&client, *port)))
        .await
        .into_iter()
        .flatten()
        .collect();
    let targets = page_targets(&targets);
    let contexts: Vec<CdpMediaContext> = join_all(targets.iter().map(read_target))
        .await
        .into_iter()
        .flatten()
        .filter(CdpMediaContext::is_active)
        .collect();
    contexts
}

/// Синхронная обёртка для поллера. Возвращает пустой список, если runtime или
/// сеть недоступны: CDP — необязательный источник.
pub fn collect_blocking() -> Vec<CdpMediaContext> {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return Vec::new();
    };
    runtime.block_on(collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(title: &str, playing: bool, visible: bool, focused: bool) -> CdpMediaContext {
        CdpMediaContext {
            url: "https://example.com".to_string(),
            title: title.to_string(),
            artist: String::new(),
            album: String::new(),
            playing,
            paused: !playing,
            visible,
            focused,
            position_ms: 0,
            duration_ms: 0,
            score: 0,
        }
    }

    #[test]
    fn port_range_matches_legacy() {
        assert_eq!(PORTS.len(), 19);
        assert_eq!(PORTS[0], PORT_START);
        assert_eq!(PORTS[18], PORT_END);
        assert_eq!(9202..=9240, 9202..=9240);
        assert!(PORTS.windows(2).all(|pair| pair[1] == pair[0] + 1));
        assert_eq!(PORT_END - PORT_START + 1, PORTS.len() as u16);
    }

    #[test]
    fn timeouts_match_legacy_budget() {
        assert_eq!(HTTP_TIMEOUT, Duration::from_millis(350));
        assert_eq!(CONTEXTS_TTL, Duration::from_millis(600));
        assert_eq!(WS_TIMEOUT, Duration::from_millis(450));
        assert_eq!(PORTS_TTL, Duration::from_secs(10));
        assert_eq!(MAX_TARGETS, 24);
        assert_eq!(MIN_CONTEXT_SCORE, 45);
    }

    #[test]
    fn page_targets_are_filtered_and_limited() {
        let mut targets: Vec<CdpTarget> = (0..30)
            .map(|index| CdpTarget {
                target_type: Some("page".to_string()),
                url: Some(format!("https://example.com/{index}")),
                title: Some(format!("Tab {index}")),
                web_socket_debugger_url: Some(format!("ws://127.0.0.1:9222/devtools/page/{index}")),
            })
            .collect();
        targets.push(CdpTarget {
            target_type: Some("service_worker".to_string()),
            web_socket_debugger_url: Some("ws://127.0.0.1:9222/devtools/page/sw".to_string()),
            ..CdpTarget::default()
        });
        let pages = page_targets(&targets);
        assert_eq!(pages.len(), MAX_TARGETS);
        assert!(
            pages
                .iter()
                .all(|page| page.target_type.as_deref() == Some("page"))
        );

        let without_socket = vec![CdpTarget {
            target_type: Some("page".to_string()),
            web_socket_debugger_url: None,
            ..CdpTarget::default()
        }];
        assert!(page_targets(&without_socket).is_empty());
    }

    #[test]
    fn best_match_applies_legacy_weights_and_threshold() {
        let contexts = vec![
            context("Unrelated page", true, true, false),
            context("Song - YouTube Music", false, false, false),
        ];
        let matched = best_match(&contexts, "Song", "", "").expect("match");
        assert_eq!(matched.title, "Song - YouTube Music");
        assert_eq!(matched.score, 100);

        // Прокрутка вкладки ниже порога не считается совпадением.
        let quiet = vec![context("Unrelated page", false, false, false)];
        assert_eq!(best_match(&quiet, "Different", "", ""), None);

        // Focused + playing побеждает более точный, но фоновый контекст.
        let contexts = vec![
            context("Song - YouTube Music", false, false, false),
            context("Song live", true, true, true),
        ];
        let matched = best_match(&contexts, "Song", "", "").expect("match");
        assert_eq!(matched.title, "Song live");
        assert_eq!(matched.score, 100 + 50 + 25 + 100);
    }

    #[test]
    fn artist_match_adds_to_score() {
        let mut item = context("Some title", false, false, false);
        item.artist = "The Weeknd".to_string();
        let contexts = vec![item];
        assert_eq!(
            best_match(&contexts, "Song", "The Weeknd", "").map(|ctx| ctx.score),
            Some(100)
        );
    }

    #[test]
    fn active_filter_requires_playback_or_position() {
        assert!(!CdpMediaContext::default().is_active());
        assert!(
            CdpMediaContext {
                position_ms: 1000,
                ..CdpMediaContext::default()
            }
            .is_active()
        );
        assert!(
            CdpMediaContext {
                playing: true,
                ..CdpMediaContext::default()
            }
            .is_active()
        );
        assert!(
            CdpMediaContext {
                duration_ms: 1000,
                ..CdpMediaContext::default()
            }
            .is_active()
        );
    }

    #[test]
    fn evaluate_response_is_parsed_like_legacy() {
        let target = CdpTarget {
            target_type: Some("page".to_string()),
            url: Some("https://music.yandex.ru/album/1".to_string()),
            title: Some("Fallback title".to_string()),
            web_socket_debugger_url: Some("ws://127.0.0.1:9222/devtools/page/1".to_string()),
        };
        let response = r#"{"id":1,"result":{"result":{"type":"object","value":{"title":"Song","artist":"Artist","album":"Album","playing":true,"paused":false,"positionMs":1234,"durationMs":180000,"visible":true,"focused":true}}}}"#;
        let context = parse_evaluate_response(response, &target).expect("context");
        assert_eq!(context.title, "Song");
        assert_eq!(context.artist, "Artist");
        assert_eq!(context.position_ms, 1234);
        assert_eq!(context.duration_ms, 180_000);
        assert!(context.playing && !context.paused && context.visible && context.focused);
        assert_eq!(context.url, "https://music.yandex.ru/album/1");

        let empty_title = r#"{"result":{"result":{"value":{"playing":false,"title":""}}}}"#;
        let context = parse_evaluate_response(empty_title, &target).expect("context");
        assert_eq!(context.title, "Fallback title");
        assert!(context.paused);

        assert!(parse_evaluate_response("{}", &target).is_none());
        assert!(parse_evaluate_response("not json", &target).is_none());
    }

    #[test]
    fn expression_uses_media_session_and_visibility() {
        assert!(EVALUATE_EXPRESSION.contains("navigator.mediaSession.metadata"));
        assert!(EVALUATE_EXPRESSION.contains("document.querySelectorAll('audio,video')"));
        assert!(EVALUATE_EXPRESSION.contains("document.visibilityState"));
        assert!(EVALUATE_EXPRESSION.contains("document.hasFocus()"));
        assert!(EVALUATE_EXPRESSION.contains("readyState > 0"));
    }

    #[test]
    fn cache_respects_ttl_for_ports_and_contexts() {
        let now = Instant::now();
        let mut cache = CdpCache::new();
        assert!(cache.ports(now).is_none());
        assert!(cache.contexts(now).is_none());

        cache.store_ports(vec![9222], now);
        cache.store_contexts(vec![context("Song", true, true, false)], now);
        assert_eq!(cache.ports(now + PORTS_TTL / 2), Some(vec![9222]));
        assert_eq!(
            cache.contexts(now + CONTEXTS_TTL / 2).map(|items| items.len()),
            Some(1)
        );
        assert!(cache.ports(now + PORTS_TTL).is_none());
        assert!(cache.contexts(now + CONTEXTS_TTL).is_none());
    }
}
