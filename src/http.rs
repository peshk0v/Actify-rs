//! HTTP-слой для резолверов метаданных и проверки обложек.
//!
//! Сетевые вызовы спрятаны за трейтом [`Fetcher`]: тесты используют мок, а
//! релизная сборка — `reqwest` с таймаутами и лимитом размера ответа.
//! Отсутствие сети не является фатальной ошибкой: резолверы деградируют до
//! поисковых ссылок.

use std::time::Duration;

use thiserror::Error;

/// Таймаут одного HTTP-запроса (JSON/HTML/обложка).
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(6);
/// Лимит JSON/HTML-ответа.
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// Лимит изображения.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// User-Agent, который отправляют резолверы.
pub const USER_AGENT: &str = concat!("Actify/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Error)]
pub enum HttpError {
    #[error("HTTP-запрос не выполнен: {0}")]
    Transport(String),
    #[error("ответ превышает лимит {limit} байт")]
    TooLarge { limit: usize },
}

/// Метод запроса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
}

/// Нормализованный ответ.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub final_url: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.body).ok()
    }

    pub fn is_image(&self) -> bool {
        self.content_type
            .as_deref()
            .is_some_and(|value| value.to_lowercase().starts_with("image/"))
    }
}

/// Асинхронный HTTP-клиент, достаточный для резолверов.
#[allow(async_fn_in_trait)]
pub trait Fetcher {
    async fn fetch(
        &self,
        method: Method,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, HttpError>;
}

/// GET-запрос без дополнительных заголовков.
pub async fn get<F: Fetcher>(fetcher: &F, url: &str) -> Result<HttpResponse, HttpError> {
    fetcher.fetch(Method::Get, url, &[]).await
}

/// GET-запрос с User-Agent Actify.
pub async fn get_page<F: Fetcher>(fetcher: &F, url: &str) -> Result<HttpResponse, HttpError> {
    fetcher
        .fetch(Method::Get, url, &[("User-Agent", USER_AGENT)])
        .await
}

/// HEAD-запрос, используется валидацией обложек.
pub async fn head<F: Fetcher>(fetcher: &F, url: &str) -> Result<HttpResponse, HttpError> {
    fetcher
        .fetch(
            Method::Head,
            url,
            &[("User-Agent", USER_AGENT), ("Accept", "image/*")],
        )
        .await
}

/// GET с ограниченным диапазоном для проверки изображения.
pub async fn get_range<F: Fetcher>(fetcher: &F, url: &str) -> Result<HttpResponse, HttpError> {
    fetcher
        .fetch(
            Method::Get,
            url,
            &[
                ("User-Agent", USER_AGENT),
                ("Accept", "image/*"),
                ("Range", "bytes=0-65535"),
            ],
        )
        .await
}

/// `reqwest`-реализация [`Fetcher`].
pub struct ReqwestFetcher {
    client: reqwest::Client,
}

impl ReqwestFetcher {
    pub fn new() -> Result<Self, HttpError> {
        let client = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .gzip(true)
            .build()
            .map_err(|error| HttpError::Transport(error.to_string()))?;
        Ok(Self { client })
    }

    pub fn with_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl Fetcher for ReqwestFetcher {
    async fn fetch(
        &self,
        method: Method,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, HttpError> {
        let mut request = match method {
            Method::Get => self.client.get(url),
            Method::Head => self.client.head(url),
        };
        for (key, value) in headers {
            request = request.header(*key, *value);
        }
        let response = request
            .send()
            .await
            .map_err(|error| HttpError::Transport(error.to_string()))?;
        let status = response.status().as_u16();
        let final_url = response.url().to_string();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        if let Some(length) = response.content_length() {
            let limit = if method == Method::Head {
                0
            } else {
                MAX_IMAGE_BYTES
            };
            if limit > 0 && length as usize > limit {
                return Err(HttpError::TooLarge { limit });
            }
        }
        let body = response
            .bytes()
            .await
            .map_err(|error| HttpError::Transport(error.to_string()))?;
        if body.len() > MAX_IMAGE_BYTES {
            return Err(HttpError::TooLarge {
                limit: MAX_IMAGE_BYTES,
            });
        }
        Ok(HttpResponse {
            status,
            final_url,
            content_type,
            body: body.to_vec(),
        })
    }
}

/// Однопоточный runtime для синхронных вызовов из поллера.
pub fn current_thread_runtime() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()
}

/// Блокирующий запуск future на отдельном runtime. `None`, если runtime не создан.
pub fn block_on<F: std::future::Future>(future: F) -> Option<F::Output> {
    let runtime = current_thread_runtime()?;
    Some(runtime.block_on(future))
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// Мок-клиент: ответы выдаются по точному URL в порядке очереди.
    #[derive(Default)]
    pub struct MockFetcher {
        responses: Mutex<VecDeque<(String, HttpResponse)>>,
        pub requests: Mutex<Vec<String>>,
    }

    impl MockFetcher {
        pub fn with(self, url: &str, response: HttpResponse) -> Self {
            if let Ok(mut queue) = self.responses.lock() {
                queue.push_back((url.to_string(), response));
            }
            self
        }
    }

    impl Fetcher for MockFetcher {
        async fn fetch(
            &self,
            _method: Method,
            url: &str,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            if let Ok(mut requests) = self.requests.lock() {
                requests.push(url.to_string());
            }
            let mut queue = self
                .responses
                .lock()
                .map_err(|_| HttpError::Transport("poisoned mock".to_string()))?;
            if let Some((expected, response)) = queue.pop_front() {
                if expected == url {
                    return Ok(response);
                }
            }
            Err(HttpError::Transport("not mocked".to_string()))
        }
    }

    pub fn response(status: u16, content_type: &str, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            final_url: "https://example.com".to_string(),
            content_type: Some(content_type.to_string()),
            body: body.as_bytes().to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{MockFetcher, response};
    use super::*;

    #[test]
    fn responses_expose_text_json_and_image_flags() {
        let json = response(200, "application/json", r#"{"a":1}"#);
        assert!(json.ok());
        assert!(!json.is_image());
        let value: Option<serde_json::Value> = json.json();
        assert_eq!(value.expect("json")["a"], 1);

        let image = response(200, "image/jpeg", "bytes");
        assert!(image.is_image());
        assert!(!response(404, "image/jpeg", "").ok());
        assert_eq!(response(200, "text/html", "").text(), "");
    }

    #[tokio::test]
    async fn mock_fetcher_routes_by_url() {
        let fetcher =
            MockFetcher::default().with("https://example.com/a", response(200, "text/html", "page"));
        assert_eq!(
            get(&fetcher, "https://example.com/a").await.expect("get").text(),
            "page"
        );
        assert!(get(&fetcher, "https://example.com/b").await.is_err());
    }

    #[test]
    fn block_on_runs_future_outside_runtime() {
        let value = block_on(async { 40 + 2 }).expect("runtime");
        assert_eq!(value, 42);
    }
}
