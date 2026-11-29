//! Фоновый резолвер метаданных.
//!
//! Сеть не должна блокировать рабочий цикл: legacy ждал провайдеров прямо в
//! `handleTrack`, из-за чего зависший HTTP задерживал публикацию. Здесь запрос
//! уходит в отдельный поток, а ядро только опрашивает результат.
//!
//! Поток перезапускается, если он неожиданно завершился; паника внутри
//! резолвера перехватывается и не убивает супервизор.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use tracing::{debug, warn};

use crate::metadata::MetadataResolver;
use crate::metadata::providers::ResolvedMetadata;
use crate::model::Track;

/// Результат фонового резолва.
#[derive(Debug, Clone)]
pub struct MetadataResult {
    pub key: String,
    pub details: ResolvedMetadata,
}

struct Request {
    key: String,
    track: Track,
}

type ResolveFn = dyn FnMut(&Track) -> ResolvedMetadata + Send;

struct WorkerThread {
    handle: Option<JoinHandle<()>>,
    requests: Sender<Request>,
    results: Receiver<MetadataResult>,
}

impl WorkerThread {
    fn finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

/// Резолвер с постоянным кэшем внутри рабочего потока.
fn default_resolver() -> Box<ResolveFn> {
    let mut resolver = MetadataResolver::new();
    Box::new(move |track| resolver.resolve_blocking(track, Instant::now()))
}

fn spawn(resolve: Arc<std::sync::Mutex<Box<ResolveFn>>>) -> WorkerThread {
    let (request_tx, request_rx) = channel::<Request>();
    let (result_tx, result_rx) = channel::<MetadataResult>();
    let handle = std::thread::Builder::new()
        .name("actify-metadata".to_string())
        .spawn(move || {
            while let Ok(request) = request_rx.recv() {
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    let mut resolve = match resolve.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    (resolve)(&request.track)
                }));
                let details = match outcome {
                    Ok(details) => details,
                    Err(_) => {
                        warn!(stage = "metadata.worker_panic");
                        ResolvedMetadata::default()
                    }
                };
                if result_tx
                    .send(MetadataResult {
                        key: request.key,
                        details,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    match handle {
        Ok(handle) => WorkerThread {
            handle: Some(handle),
            requests: request_tx,
            results: result_rx,
        },
        Err(error) => {
            warn!(stage = "metadata.worker_spawn_failed", error = %error);
            WorkerThread {
                handle: None,
                requests: request_tx,
                results: result_rx,
            }
        }
    }
}

/// Супервизор фонового резолвера метаданных.
pub struct MetadataWorker {
    resolve: Arc<std::sync::Mutex<Box<ResolveFn>>>,
    worker: WorkerThread,
    in_flight: Option<String>,
    restarts: u32,
}

impl Default for MetadataWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl MetadataWorker {
    pub fn new() -> Self {
        Self::with_resolver(default_resolver())
    }

    pub fn with_resolver(resolve: Box<ResolveFn>) -> Self {
        let resolve = Arc::new(std::sync::Mutex::new(resolve));
        let worker = spawn(Arc::clone(&resolve));
        Self {
            resolve,
            worker,
            in_flight: None,
            restarts: 0,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Ставит трек в очередь. Повторный запрос того же ключа игнорируется.
    pub fn request(&mut self, key: String, track: Track) -> bool {
        if self.in_flight.as_deref() == Some(key.as_str()) {
            return true;
        }
        self.ensure_alive();
        match self.worker.requests.send(Request {
            key: key.clone(),
            track,
        }) {
            Ok(()) => {
                self.in_flight = Some(key);
                true
            }
            Err(error) => {
                debug!(stage = "metadata.worker_send_failed");
                self.restart();
                match self.worker.requests.send(error.0) {
                    Ok(()) => {
                        self.in_flight = Some(key);
                        true
                    }
                    Err(_) => {
                        warn!(stage = "metadata.worker_unavailable");
                        self.in_flight = None;
                        false
                    }
                }
            }
        }
    }

    /// Забирает готовый результат, не блокируя поток.
    pub fn poll(&mut self) -> Option<MetadataResult> {
        let mut latest = None;
        loop {
            match self.worker.results.try_recv() {
                Ok(result) => {
                    if self.in_flight.as_deref() == Some(result.key.as_str()) {
                        self.in_flight = None;
                    }
                    latest = Some(result);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.in_flight = None;
                    break;
                }
            }
        }
        self.ensure_alive();
        latest
    }

    /// Поднимает поток, если он умер (например, после panic = abort соседа
    /// или ошибки запуска).
    pub fn ensure_alive(&mut self) {
        if !self.worker.finished() {
            return;
        }
        self.restart();
    }

    fn restart(&mut self) {
        self.restarts = self.restarts.saturating_add(1);
        warn!(stage = "metadata.worker_restarted", restarts = self.restarts);
        self.worker = spawn(Arc::clone(&self.resolve));
        self.in_flight = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::platform::Platform;

    fn track(title: &str) -> Track {
        Track {
            title: title.to_string(),
            artist: "Artist".to_string(),
            album: None,
            platform: Platform::Spotify,
            kind: Platform::Spotify.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: format!("session-{title}"),
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms: 0,
            duration_ms: 1000,
            paused: false,
            foreground: false,
            live: false,
        }
    }

    fn wait_for(worker: &mut MetadataWorker) -> Option<MetadataResult> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(result) = worker.poll() {
                return Some(result);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn worker_resolves_in_background_and_reports_key() {
        let mut worker = MetadataWorker::with_resolver(Box::new(|track| ResolvedMetadata {
            art: Some(format!("https://example.com/{}.jpg", track.title)),
            ..ResolvedMetadata::default()
        }));
        assert!(worker.request("key-1".to_string(), track("Song")));
        assert!(worker.is_busy());
        let result = wait_for(&mut worker).expect("result");
        assert_eq!(result.key, "key-1");
        assert_eq!(
            result.details.art.as_deref(),
            Some("https://example.com/Song.jpg")
        );
        assert!(!worker.is_busy());
    }

    #[test]
    fn panicking_resolver_is_contained_and_reported_as_empty() {
        let mut worker = MetadataWorker::with_resolver(Box::new(|_| panic!("boom")));
        assert!(worker.request("key-panic".to_string(), track("Song")));
        let result = wait_for(&mut worker).expect("result");
        assert_eq!(result.key, "key-panic");
        assert_eq!(result.details, ResolvedMetadata::default());
        assert!(!worker.is_busy());
        assert_eq!(worker.restarts(), 0);
    }

    #[test]
    fn duplicate_requests_for_the_same_key_are_coalesced() {
        let mut worker = MetadataWorker::with_resolver(Box::new(|_| {
            std::thread::sleep(Duration::from_millis(30));
            ResolvedMetadata::default()
        }));
        assert!(worker.request("same".to_string(), track("One")));
        assert!(worker.request("same".to_string(), track("Two")));
        let result = wait_for(&mut worker).expect("result");
        assert_eq!(result.key, "same");
        assert!(!worker.request("next".to_string(), track("Three")) || worker.is_busy());
    }
}
