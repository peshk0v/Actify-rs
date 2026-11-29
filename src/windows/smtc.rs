use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use ::windows::Foundation::TimeSpan;
use ::windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionMediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use ::windows::Storage::Streams::DataReader;
use ::windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::consts::{
    FALLBACK_ARTIST, FALLBACK_TITLE, SMTC_POLL_INTERVAL, SMTC_READ_TIMEOUT, SMTC_RESTART_BASE,
    SMTC_RESTART_COOLDOWN, SMTC_RESTART_MAX, SMTC_STALL_TIMEOUT, SMTC_SUPERVISOR_STEP,
};
use crate::latest::Latest;
use crate::model::{MediaSnapshot, Track, now_unix_ms};
use crate::platform::{Platform, detect_from_source};

#[derive(Debug, Error)]
pub enum SmtcError {
    #[error("WinRT: {0}")]
    WinRt(#[from] ::windows::core::Error),
    #[error("не удалось инициализировать COM: {0}")]
    Com(String),
    #[error("поток SMTC завершился с паникой")]
    Panicked,
    #[error("не удалось запустить поток SMTC: {0}")]
    Thread(String),
}

#[derive(Debug, Default)]
pub struct Heartbeat {
    ticks: AtomicU64,
}

impl Heartbeat {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn beat(&self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }

    pub fn ticks(&self) -> u64 {
        self.ticks.load(Ordering::Relaxed)
    }
}

pub struct PollerHandle {
    stop: Arc<AtomicBool>,
    heartbeat: Arc<Heartbeat>,
    thread: Option<JoinHandle<()>>,
}

impl PollerHandle {
    pub fn heartbeat(&self) -> Arc<Heartbeat> {
        Arc::clone(&self.heartbeat)
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            warn!(stage = "smtc.poller_panicked");
        }
    }
}

impl Drop for PollerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn spawn(slot: Arc<Latest<MediaSnapshot>>) -> PollerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let heartbeat = Arc::new(Heartbeat::new());
    let thread = {
        let stop = Arc::clone(&stop);
        let heartbeat = Arc::clone(&heartbeat);
        thread::Builder::new()
            .name("actify-smtc".to_string())
            .spawn(move || poller_main(slot, stop, heartbeat))
            .map_err(|error| SmtcError::Thread(error.to_string()))
    };
    match thread {
        Ok(handle) => PollerHandle {
            stop,
            heartbeat,
            thread: Some(handle),
        },
        Err(error) => {
            warn!(stage = "smtc.spawn_failed", error = %error);
            PollerHandle {
                stop,
                heartbeat,
                thread: None,
            }
        }
    }
}

pub fn init_mta() -> Result<(), SmtcError> {
    match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        Ok(()) => Ok(()),
        Err(error) => {
            let code = error.code().0;
            if code == 0x8001_0106u32 as i32 || code == 0x0000_0001 {
                Ok(())
            } else {
                Err(SmtcError::Com(format!("{error}")))
            }
        }
    }
}

pub fn request_manager() -> Result<GlobalSystemMediaTransportControlsSessionManager, SmtcError> {
    let operation = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?;
    Ok(operation.join()?)
}

fn poller_main(slot: Arc<Latest<MediaSnapshot>>, stop: Arc<AtomicBool>, heartbeat: Arc<Heartbeat>) {
    if let Err(error) = init_mta() {
        warn!(stage = "smtc.com_init_failed", error = %error);
        return;
    }
    let mut backoff = crate::supervisor::Backoff::new(SMTC_RESTART_BASE, SMTC_RESTART_MAX);
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let (progress_tx, progress_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let reader_stop = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            Arc::clone(&slot),
            Arc::clone(&stop),
            Arc::clone(&reader_stop),
            Arc::clone(&heartbeat),
            progress_tx,
        );
        let mut last_progress = Instant::now();
        let mut healthy = true;
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            match progress_rx.recv_timeout(SMTC_SUPERVISOR_STEP) {
                Ok(Ok(())) => {
                    last_progress = Instant::now();
                    backoff.reset();
                }
                Ok(Err(error)) => {
                    warn!(stage = "smtc.reader_failed", error = %error);
                    healthy = false;
                    break;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // Зависший TryGetMediaPropertiesAsync/thumbnail: ридер не
                    // присылает прогресс, значит его нужно пересоздать.
                    if last_progress.elapsed() >= SMTC_READ_TIMEOUT {
                        warn!(
                            stage = "smtc.read_timeout",
                            timeout_ms = SMTC_READ_TIMEOUT.as_millis() as u64
                        );
                        healthy = false;
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    healthy = false;
                    break;
                }
            }
        }
        reader_stop.store(true, Ordering::Relaxed);
        // Зависший WinRT-вызов нельзя прервать: поток остаётся отсоединённым,
        // а менеджер пересоздаётся в новом ридере.
        drop(reader);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if !healthy {
            let delay = backoff.next_delay();
            debug!(
                stage = "smtc.reader_restart",
                delay_ms = delay.as_millis() as u64,
                attempt = backoff.attempt()
            );
            crate::supervisor::sleep_unless_stopped(&stop, delay);
        }
    }
    info!(stage = "smtc.stopped");
}

fn spawn_reader(
    slot: Arc<Latest<MediaSnapshot>>,
    stop: Arc<AtomicBool>,
    reader_stop: Arc<AtomicBool>,
    heartbeat: Arc<Heartbeat>,
    progress: std::sync::mpsc::Sender<Result<(), String>>,
) -> Option<JoinHandle<()>> {
    let spawned = thread::Builder::new()
        .name("actify-smtc-reader".to_string())
        .spawn(move || {
            if let Err(error) = reader_main(&slot, &stop, &reader_stop, &heartbeat, &progress) {
                let _ = progress.send(Err(error.to_string()));
            }
        });
    match spawned {
        Ok(handle) => Some(handle),
        Err(error) => {
            warn!(stage = "smtc.reader_spawn_failed", error = %error);
            None
        }
    }
}

fn reader_main(
    slot: &Latest<MediaSnapshot>,
    stop: &AtomicBool,
    reader_stop: &AtomicBool,
    heartbeat: &Heartbeat,
    progress: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), SmtcError> {
    init_mta()?;
    let manager = request_manager()?;
    info!(
        stage = "smtc.started",
        interval_ms = SMTC_POLL_INTERVAL.as_millis() as u64
    );
    let mut previous: Option<MediaSnapshot> = None;
    let mut last_selected: Option<String> = None;
    let mut thumbnails = ThumbnailCache::default();
    while !stop.load(Ordering::Relaxed) && !reader_stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        match read_snapshot(&manager, &mut last_selected, &mut thumbnails) {
            Ok(snapshot) => {
                heartbeat.beat();
                let changed = previous
                    .as_ref()
                    .is_none_or(|previous| !previous.same_content(&snapshot));
                if changed {
                    debug!(
                        stage = "smtc.snapshot",
                        tracks = snapshot.tracks.len(),
                        title = snapshot.primary.as_ref().map(|track| track.title.as_str()),
                        platform = snapshot.primary.as_ref().map(|track| track.platform.key()),
                        paused = snapshot.primary.as_ref().is_some_and(|track| track.paused),
                    );
                    slot.publish(snapshot.clone());
                    previous = Some(snapshot);
                }
            }
            Err(error) => {
                heartbeat.beat();
                warn!(stage = "smtc.read_failed", error = %error);
            }
        }
        let _ = progress.send(Ok(()));
        let elapsed = started.elapsed();
        if elapsed < SMTC_POLL_INTERVAL {
            thread::sleep(SMTC_POLL_INTERVAL - elapsed);
        }
    }
    info!(stage = "smtc.reader_stopped");
    Ok(())
}

pub fn read_once() -> Result<MediaSnapshot, SmtcError> {
    thread::scope(|scope| {
        scope
            .spawn(|| -> Result<MediaSnapshot, SmtcError> {
                init_mta()?;
                let manager = request_manager()?;
                let mut last_selected = None;
                let mut thumbnails = ThumbnailCache::default();
                read_snapshot(&manager, &mut last_selected, &mut thumbnails)
            })
            .join()
            .map_err(|_| SmtcError::Panicked)
            .and_then(|result| result)
    })
}

pub fn count_sessions() -> Result<usize, SmtcError> {
    thread::scope(|scope| {
        scope
            .spawn(|| -> Result<usize, SmtcError> {
                init_mta()?;
                let manager = request_manager()?;
                let sessions = manager.GetSessions()?;
                Ok(sessions.Size()? as usize)
            })
            .join()
            .map_err(|_| SmtcError::Panicked)
            .and_then(|result| result)
    })
}

struct SessionCandidate {
    track: Track,
    playing: bool,
    paused: bool,
    score: i32,
}

struct SessionIdentity {
    session_key: String,
}

/// Кэш thumbnail текущей сессии: байты читаются только при смене трека.
#[derive(Debug, Default)]
struct ThumbnailCache {
    session_key: Option<String>,
    artwork: Option<String>,
}

impl ThumbnailCache {
    fn artwork_for(
        &mut self,
        session_key: &str,
        properties: &GlobalSystemMediaTransportControlsSessionMediaProperties,
    ) -> Option<String> {
        if self.session_key.as_deref() == Some(session_key) {
            return self.artwork.clone();
        }
        let artwork = read_thumbnail(properties);
        self.session_key = Some(session_key.to_string());
        self.artwork = artwork.clone();
        artwork
    }
}

/// Читает SMTC thumbnail и сохраняет его в локальный кэш.
///
/// Legacy сохранял `current-art.jpg` через `DataReader` и перезаписывал файл
/// каждый тик. Здесь имя файла — хэш байтов, поэтому одинаковый thumbnail не
/// перезаписывается, а UI получает `file://`-URL.
fn read_thumbnail(properties: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<String> {
    let reference = properties.Thumbnail().ok()?;
    let stream = reference.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size as usize > crate::artwork::SMTC_THUMBNAIL_MAX_BYTES {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut buffer = vec![0u8; size as usize];
    reader.ReadBytes(&mut buffer).ok()?;
    let path = crate::artwork::store_local_thumbnail(&buffer)?;
    crate::artwork::file_url(&path)
}

fn read_snapshot(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    last_selected: &mut Option<String>,
    thumbnails: &mut ThumbnailCache,
) -> Result<MediaSnapshot, SmtcError> {
    let captured_at = Instant::now();
    let preferred = manager.GetCurrentSession().ok();
    let preferred_identity = preferred.as_ref().and_then(|session| read_identity(session).ok());
    let sessions = manager.GetSessions()?;
    let count = sessions.Size()?;
    let mut candidates: Vec<SessionCandidate> = Vec::with_capacity(count as usize);
    for index in 0..count {
        let session = sessions.GetAt(index)?;
        let is_preferred = match (&preferred_identity, read_identity(&session)) {
            (Some(identity), Ok(own)) => identity.session_key == own.session_key,
            _ => false,
        };
        match read_candidate(&session, is_preferred, last_selected.as_deref()) {
            Ok(Some(candidate)) => candidates.push(candidate),
            Ok(None) => {}
            Err(error) => debug!(stage = "smtc.session_skipped", error = %error),
        }
    }
    let primary_index = select_primary_index(&candidates);
    if let Some(index) = primary_index {
        let key = candidates[index].track.session_key.clone();
        if let Ok(session) = sessions.GetAt(index as u32)
            && let Ok(properties) = session
                .TryGetMediaPropertiesAsync()
                .and_then(|operation| operation.join())
        {
            candidates[index].track.artwork_url = thumbnails.artwork_for(&key, &properties);
        }
        *last_selected = Some(key);
    }
    let primary = primary_index.map(|index| candidates[index].track.clone());
    let tracks = published_order(&candidates)
        .into_iter()
        .map(|index| candidates[index].track.clone())
        .collect();
    Ok(MediaSnapshot {
        tracks,
        primary,
        captured_at_ms: now_unix_ms(),
        captured_at,
    })
}

fn read_identity(session: &GlobalSystemMediaTransportControlsSession) -> Result<SessionIdentity, SmtcError> {
    let source = session.SourceAppUserModelId()?.to_string_lossy();
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = properties
        .Title()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let artist = properties
        .Artist()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let album = properties
        .AlbumTitle()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let duration_ms = session
        .GetTimelineProperties()
        .ok()
        .and_then(|timeline| timeline.EndTime().ok())
        .map(ticks_to_ms)
        .unwrap_or_default();
    Ok(SessionIdentity {
        session_key: session_key(&source, &title, &artist, &album, duration_ms),
    })
}

fn read_candidate(
    session: &GlobalSystemMediaTransportControlsSession,
    preferred: bool,
    last_selected: Option<&str>,
) -> Result<Option<SessionCandidate>, SmtcError> {
    let playback = session.GetPlaybackInfo()?;
    let status = playback.PlaybackStatus()?;
    let playing = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let paused = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused;
    if !playing && !paused {
        return Ok(None);
    }
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let raw_title = properties
        .Title()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    if raw_title.trim().is_empty() {
        return Ok(None);
    }
    let source = session.SourceAppUserModelId()?.to_string_lossy();
    let Some(platform) = detect_from_source(&source) else {
        debug!(stage = "smtc.source_unsupported", source = %source);
        return Ok(None);
    };
    let raw_artist = properties
        .Artist()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let raw_album = properties
        .AlbumTitle()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let timeline = session.GetTimelineProperties()?;
    let position_ms = timeline.Position().map(ticks_to_ms).unwrap_or_default();
    let duration_ms = timeline.EndTime().map(ticks_to_ms).unwrap_or_default();
    let key = session_key(&source, &raw_title, &raw_artist, &raw_album, duration_ms);
    let (title, artist, album) = normalize_metadata(platform, &raw_title, &raw_artist, &raw_album);
    let score = candidate_score(playing, paused, preferred, platform, last_selected, &key);
    Ok(Some(SessionCandidate {
        track: Track {
            title,
            artist,
            album,
            platform,
            kind: platform.kind(),
            source: source.clone(),
            source_group: Some(source_group(&source, platform)),
            session_key: key,
            source_url: None,
            site: None,
            source_context: None,
            artwork_url: None,
            position_ms,
            duration_ms,
            paused,
            foreground: false,
            live: platform.is_live(),
        },
        playing,
        paused,
        score,
    }))
}

pub fn session_key(source: &str, title: &str, artist: &str, album: &str, duration_ms: u64) -> String {
    format!("{source}\u{0}{title}\u{0}{artist}\u{0}{album}\u{0}{duration_ms}")
}

pub fn source_group(source: &str, platform: Platform) -> String {
    match crate::detect::source_kind(source) {
        crate::detect::SourceKind::Browser => format!("browser:{}", platform.key()),
        _ if source.trim().is_empty() => platform.key().to_string(),
        _ => source.to_string(),
    }
}

pub fn candidate_score(
    playing: bool,
    paused: bool,
    preferred: bool,
    platform: Platform,
    last_selected: Option<&str>,
    current_key: &str,
) -> i32 {
    let mut score = if playing {
        100
    } else if paused {
        10
    } else {
        0
    };
    if preferred {
        score += 70;
    }
    if !platform.is_browser() {
        score += 20;
    }
    if last_selected == Some(current_key) {
        score += 90;
    }
    score
}

fn select_primary_index(candidates: &[SessionCandidate]) -> Option<usize> {
    let playing: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.playing)
        .map(|(index, _)| index)
        .collect();
    let pool = if playing.is_empty() {
        candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.paused)
            .map(|(index, _)| index)
            .take(1)
            .collect::<Vec<_>>()
    } else {
        playing
    };
    pool.into_iter().max_by_key(|index| candidates[*index].score)
}

fn published_order(candidates: &[SessionCandidate]) -> Vec<usize> {
    let mut order: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| !candidate.track.platform.is_browser())
        .map(|(index, _)| index)
        .collect();
    let best_browser = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.track.platform.is_browser())
        .max_by_key(|(_, candidate)| candidate.score)
        .map(|(index, _)| index);
    if let Some(index) = best_browser {
        order.push(index);
    }
    order.sort_by(|left, right| {
        candidates[*right]
            .score
            .cmp(&candidates[*left].score)
            .then_with(|| {
                candidates[*left]
                    .track
                    .platform
                    .key()
                    .cmp(candidates[*right].track.platform.key())
            })
    });
    order
}

fn ticks_to_ms(value: TimeSpan) -> u64 {
    if value.Duration <= 0 {
        0
    } else {
        (value.Duration / 10_000) as u64
    }
}

pub fn normalize_metadata(
    platform: Platform,
    title: &str,
    artist: &str,
    album: &str,
) -> (String, String, Option<String>) {
    let title = if title.trim().is_empty() {
        FALLBACK_TITLE.to_string()
    } else {
        title.trim().to_string()
    };
    let mut artist = artist.trim().to_string();
    let mut album = album.trim().to_string();
    if platform.is_video() {
        artist = String::new();
    }
    if platform == Platform::Apple
        && album.is_empty()
        && let Some((left, right)) = split_apple_artist(&artist)
    {
        artist = left;
        album = right;
    }
    if artist.is_empty() && !platform.is_video() {
        artist = FALLBACK_ARTIST.to_string();
    }
    let album = if album.is_empty() { None } else { Some(album) };
    (title, artist, album)
}

fn split_apple_artist(artist: &str) -> Option<(String, String)> {
    for separator in [" — ", " - "] {
        if let Some(position) = artist.find(separator)
            && position > 0
        {
            let left = artist[..position].trim().to_string();
            let right = artist[position + separator.len()..].trim().to_string();
            if !left.is_empty() && !right.is_empty() {
                return Some((left, right));
            }
        }
    }
    None
}

pub struct PollerWatchdog {
    heartbeat: Arc<Heartbeat>,
    sampled_ticks: AtomicU64,
    sampled_at: std::sync::Mutex<Instant>,
    last_restart: std::sync::Mutex<Option<Instant>>,
}

impl PollerWatchdog {
    pub fn new(heartbeat: Arc<Heartbeat>) -> Self {
        Self {
            sampled_ticks: AtomicU64::new(heartbeat.ticks()),
            sampled_at: std::sync::Mutex::new(Instant::now()),
            heartbeat,
            last_restart: std::sync::Mutex::new(None),
        }
    }

    pub fn stalled(&self, now: Instant) -> bool {
        let ticks = self.heartbeat.ticks();
        let sampled = self.sampled_ticks.load(Ordering::Relaxed);
        if ticks != sampled {
            self.sampled_ticks.store(ticks, Ordering::Relaxed);
            if let Ok(mut at) = self.sampled_at.lock() {
                *at = now;
            }
            return false;
        }
        let elapsed = self
            .sampled_at
            .lock()
            .map(|at| now.saturating_duration_since(*at))
            .unwrap_or_default();
        if elapsed < SMTC_STALL_TIMEOUT {
            return false;
        }
        let mut last_restart = match self.last_restart.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(previous) = *last_restart
            && now.saturating_duration_since(previous) < SMTC_RESTART_COOLDOWN
        {
            return false;
        }
        *last_restart = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(platform: Platform, key: &str, playing: bool, paused: bool, score: i32) -> SessionCandidate {
        SessionCandidate {
            track: Track {
                title: format!("track-{key}"),
                artist: "artist".to_string(),
                album: None,
                platform,
                kind: platform.kind(),
                source: "source".to_string(),
                source_group: None,
                session_key: key.to_string(),
                source_url: None,
                site: None,
                source_context: None,
                artwork_url: None,
                position_ms: 0,
                duration_ms: 1000,
                paused,
                foreground: false,
                live: platform.is_live(),
            },
            playing,
            paused,
            score,
        }
    }

    #[test]
    fn empty_snapshot_has_no_primary() {
        let candidates: Vec<SessionCandidate> = Vec::new();
        assert_eq!(select_primary_index(&candidates), None);
        assert!(published_order(&candidates).is_empty());
    }

    #[test]
    fn playing_candidates_win_over_paused_ones() {
        let candidates = vec![
            candidate(Platform::Spotify, "paused", false, true, 10),
            candidate(Platform::Yandex, "playing", true, false, 100),
        ];
        assert_eq!(select_primary_index(&candidates), Some(1));
    }

    #[test]
    fn paused_fallback_returns_first_paused_candidate() {
        let candidates = vec![
            candidate(Platform::Spotify, "first", false, true, 10),
            candidate(Platform::Yandex, "second", false, true, 200),
        ];
        assert_eq!(select_primary_index(&candidates), Some(0));
    }

    #[test]
    fn score_matches_legacy_weights() {
        assert_eq!(
            candidate_score(true, false, true, Platform::Spotify, None, "key"),
            100 + 70 + 20
        );
        assert_eq!(
            candidate_score(false, true, false, Platform::Browser, None, "key"),
            10
        );
        assert_eq!(
            candidate_score(true, false, false, Platform::Spotify, Some("key"), "key"),
            100 + 20 + 90
        );
        assert_eq!(
            candidate_score(false, false, false, Platform::Spotify, None, "key"),
            20
        );
    }

    #[test]
    fn published_tracks_keep_all_desktop_players_and_one_browser() {
        let candidates = vec![
            candidate(Platform::Browser, "browser-low", true, false, 100),
            candidate(Platform::Browser, "browser-high", true, false, 300),
            candidate(Platform::Spotify, "spotify", true, false, 120),
            candidate(Platform::Yandex, "yandex", true, false, 90),
        ];
        let order = published_order(&candidates);
        let keys: Vec<&str> = order
            .iter()
            .map(|index| candidates[*index].track.session_key.as_str())
            .collect();
        assert_eq!(keys, vec!["browser-high", "spotify", "yandex"]);
    }

    #[test]
    fn normalization_applies_legacy_fallbacks() {
        assert_eq!(
            normalize_metadata(Platform::Spotify, "  ", "", ""),
            (FALLBACK_TITLE.to_string(), FALLBACK_ARTIST.to_string(), None)
        );
        assert_eq!(
            normalize_metadata(Platform::YouTube, "Clip", "Some Channel", ""),
            ("Clip".to_string(), String::new(), None)
        );
        assert_eq!(
            normalize_metadata(Platform::Apple, "Song", "Artist — Album", ""),
            (
                "Song".to_string(),
                "Artist".to_string(),
                Some("Album".to_string())
            )
        );
        assert_eq!(
            normalize_metadata(Platform::Apple, "Song", "Artist - Album", "Real Album"),
            (
                "Song".to_string(),
                "Artist - Album".to_string(),
                Some("Real Album".to_string())
            )
        );
        assert_eq!(
            normalize_metadata(Platform::Kick, "Stream", "", ""),
            ("Stream".to_string(), String::new(), None)
        );
    }

    #[test]
    fn session_key_matches_legacy_layout() {
        assert_eq!(
            session_key("Spotify.exe", "Song", "Artist", "Album", 1000),
            "Spotify.exe\u{0}Song\u{0}Artist\u{0}Album\u{0}1000"
        );
    }

    #[test]
    fn source_group_is_platform_scoped_for_browsers() {
        assert_eq!(source_group("Chrome", Platform::Browser), "browser:browser");
        assert_eq!(source_group("Chrome", Platform::Yandex), "browser:yandex");
        assert_eq!(
            source_group("Spotify.exe", Platform::Spotify),
            "Spotify.exe".to_string()
        );
        assert_eq!(source_group("", Platform::Kick), "kick".to_string());
    }

    #[test]
    fn yandex_music_desktop_is_not_grouped_as_browser() {
        for source in [
            "YandexMusic",
            "YandexMusic.exe",
            "ru.yandex.desktop.music",
            "Yandex Music",
        ] {
            assert_eq!(
                source_group(source, Platform::Yandex),
                source,
                "{source} must stay a desktop session"
            );
            assert!(!source_group(source, Platform::Yandex).starts_with("browser:"));
        }
        assert_eq!(source_group("YandexBrowser", Platform::Yandex), "browser:yandex");
    }

    #[test]
    fn timespan_conversion_is_clamped() {
        assert_eq!(ticks_to_ms(TimeSpan { Duration: 0 }), 0);
        assert_eq!(ticks_to_ms(TimeSpan { Duration: -10 }), 0);
        assert_eq!(ticks_to_ms(TimeSpan { Duration: 10_000 }), 1);
        assert_eq!(ticks_to_ms(TimeSpan { Duration: 25_500_000 }), 2_550);
    }

    #[test]
    fn watchdog_detects_stalled_poller_once_per_cooldown() {
        let heartbeat = Arc::new(Heartbeat::new());
        let watchdog = PollerWatchdog::new(Arc::clone(&heartbeat));
        let start = Instant::now();
        assert!(!watchdog.stalled(start));
        assert!(!watchdog.stalled(start + SMTC_STALL_TIMEOUT / 2));
        assert!(watchdog.stalled(start + SMTC_STALL_TIMEOUT + SMTC_POLL_INTERVAL));
        assert!(!watchdog.stalled(start + SMTC_STALL_TIMEOUT * 2));
        heartbeat.beat();
        assert!(!watchdog.stalled(start + SMTC_STALL_TIMEOUT * 3));
    }
}
