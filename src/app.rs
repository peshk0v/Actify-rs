//! Рабочий поток ядра: SMTC → resolver → Discord, команды UI и события для окна.
//!
//! Поток владеет [`PresenceManager`] и [`Resolver`], поэтому все сетевые вызовы
//! (Discord IPC, метаданные, обложки) остаются здесь. Окно Slint получает только
//! готовые [`Event`] через [`UiService::publish`]; UI присылает [`CommandEvent`]
//! по mpsc-каналу.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use crate::config::LoadedConfig;
use crate::consts::APP_VERSION;
use crate::latest::{Latest, Waited};
use crate::metadata::worker::MetadataWorker;
use crate::model::{MediaSnapshot, Track, now_unix_ms};
use crate::paths::AppPaths;
use crate::presence::ipc::DEFAULT_PIPE_PREFIX;
use crate::presence::{Outcome, PresenceManager, default_connector};
use crate::resolver::{Decision, Resolver};
use crate::ui::command::CommandEvent;
use crate::ui::service::UiService;
use crate::ui::{self, Event, NowPlayingView, UpdateStatus};
use crate::windows::desktop::{self, DesktopSnapshot};
use crate::windows::smtc::{self, PollerWatchdog};

/// Ритм рабочего цикла: UI перерисовывается каждые 250 мс.
const LOOP_STEP: Duration = Duration::from_millis(100);
/// Как часто переопубликовывать статус Discord.
const DISCORD_STATUS_INTERVAL: Duration = Duration::from_secs(1);
/// Повторная попытка метаданных, если провайдер не ответил.
const METADATA_RETRY: Duration = Duration::from_secs(2);
/// Повторная отправка позиции без нового снимка SMTC.
const PROGRESS_RESEND: Duration = Duration::from_secs(1);

/// Контекст ядра: путь к конфигу, канал команд и фасад событий.
pub struct CoreContext {
    pub paths: AppPaths,
    pub loaded: LoadedConfig,
    pub service: Arc<UiService>,
    pub commands: Receiver<CommandEvent>,
    /// Окно не показывается при старте (автозапуск): перезапуск после обновления тоже скрытый.
    pub start_hidden: bool,
}

struct Runtime {
    presence: PresenceManager,
}

impl Runtime {
    fn new() -> Self {
        Self {
            presence: PresenceManager::new(default_connector()),
        }
    }

    fn apply(
        &mut self,
        resolver: &Resolver,
        config: &crate::config::Config,
        decision: Decision,
        now: Instant,
    ) -> Option<Outcome> {
        match decision {
            Decision::Publish => {
                let verdict = resolver.verdict(config)?;
                let mut track = verdict.track;
                track.artwork_url = verdict.artwork.clone();
                track.source_url = verdict.url.clone();
                Some(
                    self.presence
                        .publish(&track, publish_options(config), now, resolver.detected_at_ms()),
                )
            }
            Decision::Clear => Some(self.presence.clear(now, "filtered")),
            Decision::Hold => None,
        }
    }
}

/// Метаданные, которые попадают в обложку, ссылку и альбом.
#[derive(Debug, Clone, Default)]
struct MediaDetails {
    url: Option<String>,
    art: Option<String>,
    album: Option<String>,
}

impl MediaDetails {
    fn from_resolved(resolved: crate::metadata::providers::ResolvedMetadata) -> Self {
        Self {
            url: resolved.url,
            art: resolved.art,
            album: resolved.album,
        }
    }

    fn has_data(&self) -> bool {
        self.art.is_some() || self.url.is_some() || self.album.is_some()
    }
}

struct CurrentView {
    view: NowPlayingView,
    details: MediaDetails,
    resolved: bool,
    resolved_at: Option<Instant>,
    resolution_key: String,
    last_sent: Instant,
}

/// Запуск ядра; блокирует поток до завершения приложения.
pub fn run(context: CoreContext) -> Result<(), String> {
    let CoreContext {
        paths,
        loaded,
        service,
        commands,
        start_hidden,
    } = context;
    if loaded.origin != crate::config::ConfigOrigin::File
        && let Err(error) = loaded.config.save_atomic(&loaded.path)
    {
        warn!(stage = "config.save_failed", error = %error);
    }
    if let Err(error) = paths.ensure_directories() {
        warn!(stage = "paths.create_failed", error = %error);
    }
    if let Err(error) = std::fs::create_dir_all(ui::media_dir()) {
        warn!(stage = "ui.media_dir_failed", error = %error);
    }
    let mut config = loaded.config.clone();
    service.replace_config(config.clone());
    apply_autostart(&config);

    let mut slot = Arc::new(Latest::<MediaSnapshot>::new());
    let mut poller = smtc::spawn(Arc::clone(&slot));
    let mut watchdog = PollerWatchdog::new(poller.heartbeat());
    let desktop_slot = Arc::new(Latest::<DesktopSnapshot>::new());
    let mut desktop = desktop::spawn(Arc::clone(&desktop_slot));
    let mut desktop_seen = desktop_slot.version();
    let mut desktop_latest: Option<DesktopSnapshot> = None;
    let mut resolver = Resolver::new();
    let mut runtime = Runtime::new();
    let mut metadata = MetadataWorker::new();
    let mut seen_version = slot.version();
    let mut current: Option<CurrentView> = None;
    let mut last_status = Instant::now() - DISCORD_STATUS_INTERVAL;
    let mut running = true;
    let mut pending_update: Option<crate::updater::UpdateInfo> = None;
    service.publish(Event::Discord(ui::DiscordState::default()));
    info!(stage = "app.started", version = APP_VERSION, path = %loaded.path.display());

    while running {
        while let Ok(command) = commands.try_recv() {
            handle_command(
                command,
                &mut config,
                &service,
                &mut running,
                &paths,
                &mut pending_update,
                start_hidden,
            );
            if !running {
                break;
            }
        }
        if !running {
            break;
        }

        let now = Instant::now();
        let mut snapshot_changed = false;
        if let Waited::Fresh(tick) = slot.wait_after(seen_version, LOOP_STEP) {
            seen_version = tick.version;
            snapshot_changed = true;
            let mut snapshot = tick.value;
            apply_browser_context(&mut snapshot, desktop_latest.as_ref());
            let decision = resolver.on_snapshot(&snapshot, &config, now, now_unix_ms());
            runtime.apply(&resolver, &config, decision, now);
        } else if !slot.is_open() {
            break;
        }
        // Новый снимок рабочего стола меняет IDE-активность и браузерный контекст
        // сразу, не дожидаясь следующего тика SMTC.
        while let Waited::Fresh(tick) = desktop_slot.wait_after(desktop_seen, Duration::ZERO) {
            desktop_seen = tick.version;
            desktop_latest = Some(tick.value);
        }
        if let Some(world) = desktop_latest
            .as_ref()
            .and_then(|snapshot| snapshot.development.as_ref())
            && resolver.adopt_development(world, now, now_unix_ms())
        {
            snapshot_changed = true;
        }
        let decision = resolver.on_tick(&config, now);
        runtime.apply(&resolver, &config, decision, now);
        runtime.presence.tick(now, publish_options(&config));

        if watchdog.stalled(now) && running {
            warn!(stage = "smtc.poller_stalled");
            poller.stop();
            slot = Arc::new(Latest::<MediaSnapshot>::new());
            poller = smtc::spawn(Arc::clone(&slot));
            watchdog = PollerWatchdog::new(poller.heartbeat());
            seen_version = slot.version();
            resolver.reset();
            runtime.presence.clear(now, "smtc_restarted");
        }

        // Метаданные приходят из фонового потока: сначала забираем результат,
        // затем обогащаем им текущий трек, чтобы Discord получил обложку.
        if let Some(result) = metadata.poll() {
            let matches_current = resolver
                .current()
                .is_some_and(|track| crate::metadata::metadata_key(track) == result.key);
            if matches_current {
                resolver.apply_enrichment(
                    result.details.art.clone(),
                    result.details.url.clone(),
                    result.details.album.clone(),
                );
            }
            if let Some(entry) = current.as_mut()
                && entry.resolution_key == result.key
            {
                entry.details = MediaDetails::from_resolved(result.details);
                entry.resolved = true;
                entry.resolved_at = Some(now);
            }
        }

        current = update_view(
            current,
            resolver.current(),
            &config,
            &mut metadata,
            &service,
            snapshot_changed,
            now,
        );

        if now.duration_since(last_status) >= DISCORD_STATUS_INTERVAL {
            last_status = now;
            // Окну важно знать, запущен ли Discord, а не только открыт ли уже IPC-канал.
            let state = ui::DiscordState {
                available: runtime.presence.discord_available(now, || {
                    crate::presence::available_pipe(DEFAULT_PIPE_PREFIX).is_some()
                }),
                publishing: runtime.presence.is_connected(),
            };
            service.publish(Event::Discord(state));
        }
    }

    runtime.presence.shutdown();
    poller.stop();
    desktop.stop();
    if let Err(error) = config.save_atomic(&paths.config_file) {
        warn!(stage = "config.save_on_exit_failed", error = %error);
    }
    info!(stage = "app.stopped");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn update_view(
    current: Option<CurrentView>,
    track: Option<&Track>,
    config: &crate::config::Config,
    metadata: &mut MetadataWorker,
    service: &Arc<UiService>,
    snapshot_changed: bool,
    now: Instant,
) -> Option<CurrentView> {
    let Some(track) = track else {
        if current.is_some() {
            service.publish(Event::now_playing(NowPlayingView::default()));
        }
        return None;
    };
    let mut entry = current.unwrap_or_else(|| CurrentView {
        view: NowPlayingView::from_track(track, now),
        details: MediaDetails::default(),
        resolved: false,
        resolved_at: None,
        resolution_key: String::new(),
        last_sent: now,
    });
    let same_session = entry.view.platform == track.platform
        && entry.view.title == track.title
        && entry.view.artist == track.artist;
    let previous_art = entry.view.artwork_url.clone();
    let known_album = std::mem::take(&mut entry.view.album);
    entry.view = NowPlayingView::from_track(track, now);
    if entry.view.album.trim().is_empty() && same_session {
        entry.view.album = known_album;
    }

    let key = crate::metadata::metadata_key(track);
    if entry.resolution_key != key {
        entry.resolution_key = key.clone();
        entry.details = MediaDetails::default();
        entry.resolved = false;
        entry.resolved_at = None;
    }
    let stale = entry
        .resolved_at
        .map(|at| {
            let ttl = if entry.details.has_data() {
                crate::metadata::METADATA_TTL_SUCCESS
            } else {
                METADATA_RETRY
            };
            now.saturating_duration_since(at) >= ttl
        })
        .unwrap_or(true);
    if stale && !metadata.is_busy() {
        metadata.request(key, track.clone());
    }

    // Пока провайдер не ответил, показываем офлайн-фолбэк (поисковая ссылка,
    // иконка IDE). Ответ провайдера дополняет его, а не заменяет.
    let offline = details_from(track, &crate::metadata::offline_metadata(track));
    entry.details = MediaDetails {
        url: entry.details.url.clone().or(offline.url),
        art: entry.details.art.clone().or(offline.art),
        album: entry.details.album.clone().or(offline.album),
    };
    if entry.view.album.trim().is_empty()
        && let Some(album) = entry.details.album.clone()
    {
        entry.view.album = album;
    }
    // SMTC thumbnail — локальный `file://`: Discord его не принимает, но UI
    // показывает обложку даже без сети.
    entry.view.artwork_url = entry.details.art.clone().or_else(|| {
        track
            .artwork_url
            .clone()
            .filter(|value| value.starts_with("file://"))
    });
    entry.view.url = entry.details.url.clone();
    let art_changed = previous_art != entry.view.artwork_url;

    let visible = config.is_platform_enabled(track.platform) && !config.is_hidden(track);
    let due =
        snapshot_changed || !same_session || art_changed || entry.last_sent.elapsed() >= PROGRESS_RESEND;
    if visible && due {
        entry.last_sent = now;
        service.publish(Event::now_playing(entry.view.clone()));
    }
    Some(entry)
}

fn details_from(track: &Track, resolved: &crate::metadata::providers::ResolvedMetadata) -> MediaDetails {
    let fallback = crate::metadata::offline_metadata(track);
    MediaDetails {
        url: resolved.url.clone().or(fallback.url),
        art: resolved.art.clone().or(fallback.art),
        album: resolved.album.clone().or(fallback.album),
    }
}

/// Дополняет SMTC-снимок браузерным контекстом и IDE из потока рабочего стола.
///
/// SMTC знает только AUMID и метаданные вкладки; URL страницы и заголовки
/// вкладок приходят из UIA. Без этого `music.youtube.com` и `youtube.com/watch`
/// неразличимы, а `yandex`-сессия из Chrome остаётся «Браузером».
fn apply_browser_context(snapshot: &mut MediaSnapshot, desktop: Option<&DesktopSnapshot>) {
    let Some(desktop) = desktop else {
        return;
    };
    let Some(primary) = snapshot.primary.as_mut() else {
        return;
    };
    if !crate::browser::is_browser_platform(primary.platform) {
        return;
    }
    let (context, url) = crate::browser::context_for_track(primary, &desktop.world);
    let platform_hint = crate::browser::classify::browser_platform_hint(
        primary.source_url.as_deref(),
        primary.site.as_deref(),
        (!context.is_empty()).then_some(context.as_str()),
    );
    if context.is_empty() && url.is_none() && platform_hint.is_none() {
        return;
    }
    if let Some(url) = url.clone() {
        primary.source_url = Some(url);
        primary.site = primary.source_url.as_deref().and_then(crate::detect::url_host);
    }
    if !context.is_empty() {
        primary.source_context = Some(context);
    }
    if let Some(platform) = platform_hint {
        if platform != primary.platform {
            debug!(
                stage = "track.browser_platform",
                from = primary.platform.key(),
                to = platform.key(),
                url = primary.source_url.as_deref().unwrap_or_default(),
            );
        }
        primary.platform = platform;
        primary.kind = platform.kind();
        primary.source_group = Some(format!("browser:{}", platform.key()));
        primary.live = platform.is_live();
        if platform.is_video() {
            primary.artist.clear();
        }
        for track in &mut snapshot.tracks {
            if track.session_key == primary.session_key {
                *track = primary.clone();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_command(
    command: CommandEvent,
    config: &mut crate::config::Config,
    service: &Arc<UiService>,
    running: &mut bool,
    paths: &AppPaths,
    pending_update: &mut Option<crate::updater::UpdateInfo>,
    start_hidden: bool,
) {
    let locale = service.locale();
    match command {
        CommandEvent::Shutdown => *running = false,
        CommandEvent::Minimize | CommandEvent::Visible(_) => {}
        CommandEvent::Platform { key, enabled } => {
            if let Some(platform) = crate::platform::Platform::from_key(&key) {
                config.set_platform_enabled(platform, enabled);
                save(config, service);
                let name = ui::platform_display(platform, locale);
                let state = if enabled {
                    ui::strings::strings(locale).state_enabled
                } else {
                    ui::strings::strings(locale).state_disabled
                };
                service.toast(format!("{name}: {state}"));
            }
        }
        CommandEvent::Preference { key, .. } => {
            if let Some(preference) = ui::Preference::from_key(&key) {
                let next = !preference.is_enabled(config);
                preference.apply(config, next);
                if preference.touches_autostart() {
                    apply_autostart(config);
                }
                save(config, service);
                service.toast(preference.toast(locale, next));
            }
        }
        CommandEvent::Language(code) => {
            let next = crate::ui::strings::Locale::resolve(Some(code.as_str()), None);
            config.language = Some(next.code().to_string());
            service.set_locale(next);
            save(config, service);
        }
        CommandEvent::HideActivity { scope } => {
            if let Some(track) = service.current_track() {
                hide_activity(&scope, &track, config);
                save(config, service);
                service.toast(ui::strings::strings(locale).toast_hidden);
            }
        }
        CommandEvent::AddDomain(value) => {
            if let Some(domain) = crate::config::normalize_domain(&value)
                && !config.blocked_domains.contains(&domain)
            {
                config.blocked_domains.push(domain);
                save(config, service);
            }
        }
        CommandEvent::RemoveDomain(value) => {
            if let Some(domain) = crate::config::normalize_domain(&value) {
                config.blocked_domains.retain(|item| item != &domain);
                save(config, service);
            }
        }
        CommandEvent::OpenUrl(url) => open_url(&url),
        CommandEvent::CheckUpdates => {
            service.publish(Event::update(UpdateStatus::Checking));
            match check_updates(config) {
                Ok(Some(info)) => {
                    info!(
                        stage = "update.available",
                        version = %info.version,
                        beta = info.prerelease
                    );
                    service.publish(Event::update(UpdateStatus::Available {
                        latest: info.version.clone(),
                        notes: info.notes.clone(),
                    }));
                    *pending_update = Some(info);
                }
                Ok(None) => {
                    info!(stage = "update.up_to_date", version = APP_VERSION);
                    *pending_update = None;
                    service.publish(Event::update(UpdateStatus::UpToDate));
                }
                Err(error) => {
                    warn!(stage = "update.check_failed", error = %error);
                    *pending_update = None;
                    service.publish(Event::update(UpdateStatus::Unavailable));
                    service.toast(ui::strings::strings(locale).toast_update_failed.to_string());
                }
            }
        }
        CommandEvent::ApplyUpdate => {
            let Some(info) = pending_update.clone() else {
                warn!(stage = "update.apply_without_info");
                service.publish(Event::update(UpdateStatus::Unavailable));
                service.toast(ui::strings::strings(locale).toast_update_failed.to_string());
                return;
            };
            service.publish(Event::update(UpdateStatus::Installing));
            match install_update(&info, paths, start_hidden) {
                Ok(()) => {
                    service.toast(ui::strings::strings(locale).toast_update_started.to_string());
                    // Сначала выходим, затем helper заменяет файлы и перезапускает приложение.
                    *running = false;
                }
                Err(error) => {
                    warn!(stage = "update.apply_failed", error = %error);
                    service.publish(Event::update(UpdateStatus::Unavailable));
                    service.toast(ui::strings::strings(locale).toast_update_failed.to_string());
                }
            }
        }
    }
}

/// Проверка обновлений через GitHub Releases (`Ok(None)` — уже актуально).
fn check_updates(
    config: &crate::config::Config,
) -> Result<Option<crate::updater::UpdateInfo>, crate::updater::UpdateError> {
    crate::updater::check_for_updates(
        &config.update_repository,
        config.include_beta_updates,
        APP_VERSION,
    )
}

/// Скачивание, проверка SHA-256 и запуск отдельного helper-процесса.
fn install_update(
    info: &crate::updater::UpdateInfo,
    paths: &AppPaths,
    start_hidden: bool,
) -> Result<(), String> {
    let current_exe =
        std::env::current_exe().map_err(|error| format!("не удалось определить путь к exe: {error}"))?;
    let log_file = paths.app_data.join("updater.log");
    let options = crate::updater::PrepareOptions {
        current_exe: &current_exe,
        temp_root: &paths.temp_dir,
        log_file: &log_file,
        helper: None,
        restart_hidden: start_hidden,
    };
    let plan = crate::updater::prepare_update(info, options).map_err(|error| error.to_string())?;
    crate::updater::spawn_helper(&plan).map_err(|error| error.to_string())
}

fn hide_activity(scope: &str, track: &NowPlayingView, config: &mut crate::config::Config) {
    match scope {
        "platform" => config.set_platform_enabled(track.platform, false),
        "site" => {
            if let Some(site) = track.site.as_deref().and_then(crate::config::normalize_domain)
                && !config.blocked_domains.contains(&site)
            {
                config.blocked_domains.push(site);
            }
        }
        _ => {
            let key = activity_key(track);
            if !config.hidden_activities.contains(&key) {
                config.hidden_activities.push(key);
            }
        }
    }
}

fn save(config: &crate::config::Config, service: &Arc<UiService>) {
    let path = service.config_path();
    if let Err(error) = config.save_atomic(&path) {
        warn!(stage = "config.save_failed", error = %error, path = %path.display());
    }
    service.replace_config(config.clone());
    service.publish(Event::config(config.clone()));
}

fn apply_autostart(config: &crate::config::Config) {
    let exe = crate::windows::autostart::target_executable();
    if exe.as_os_str().is_empty() {
        warn!(stage = "autostart.exe_unknown");
        return;
    }
    crate::windows::autostart::prune_stale();
    crate::windows::autostart::apply(
        config.launch_at_startup,
        &exe.to_string_lossy(),
        config.launch_in_tray_at_startup,
    );
}

fn open_url(url: &str) {
    use ::windows::Win32::UI::Shell::ShellExecuteW;
    use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use ::windows::core::HSTRING;
    if !crate::model::is_http_url(url) {
        warn!(stage = "open_url.rejected", url = %url);
        return;
    }
    let operation = HSTRING::from("open");
    let target = HSTRING::from(url);
    unsafe {
        ShellExecuteW(None, &operation, &target, None, None, SW_SHOWNORMAL);
    }
}

/// Опции публикации Discord из конфига.
pub fn publish_options(config: &crate::config::Config) -> crate::presence::PublishOptions {
    crate::presence::PublishOptions {
        show_paused: config.show_paused_track,
        buttons: crate::presence::ButtonPolicy {
            listen: config.show_listen_button,
            watch: config.show_watch_button,
            share_actify: config.share_actify,
        },
    }
}

/// Язык интерфейса Windows: legacy выбирал RU по системной локали.
fn system_locale_hint() -> Option<String> {
    use ::windows::Win32::Globalization::{GetUserDefaultLocaleName, GetUserDefaultUILanguage};
    const CYRILLIC: [(u16, &str); 4] = [(0x19, "ru-RU"), (0x22, "uk-UA"), (0x23, "be-BY"), (0x3f, "kk-KZ")];
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
    if let Some((_, tag)) = CYRILLIC.iter().find(|(id, _)| *id == primary) {
        return Some((*tag).to_string());
    }
    let mut buffer = [0u16; 85];
    let length = unsafe { GetUserDefaultLocaleName(&mut buffer) };
    if length > 1 {
        return Some(String::from_utf16_lossy(&buffer[..length as usize - 1]));
    }
    Some("en-US".to_string())
}

/// Ключ скрытой активности (legacy `activityKey`).
pub fn activity_key(track: &NowPlayingView) -> String {
    format!(
        "{}\u{0}{}\u{0}{}",
        track.platform.canonical_name(),
        track.title,
        track.artist
    )
}

/// Поднимает рабочий поток и окно Slint. Возвращает ошибку, если UI не стартовал.
pub fn run_with_ui(paths: AppPaths, loaded: LoadedConfig, hidden: bool) -> Result<(), String> {
    let (sender, receiver): (Sender<CommandEvent>, Receiver<CommandEvent>) = std::sync::mpsc::channel();
    let locale =
        ui::strings::Locale::resolve(loaded.config.language.as_deref(), system_locale_hint().as_deref());
    let service = Arc::new(UiService::new(
        sender.clone(),
        loaded.config.clone(),
        locale,
        paths.config_file.clone(),
    ));
    let start_hidden = hidden || (loaded.config.minimize_to_tray && loaded.config.launch_in_tray_at_startup);
    let context = CoreContext {
        paths,
        loaded,
        service: Arc::clone(&service),
        commands: receiver,
        start_hidden,
    };
    let core = std::thread::Builder::new()
        .name("actify-core".to_string())
        .spawn(move || run(context))
        .map_err(|error| format!("не удалось запустить рабочий поток: {error}"))?;

    let shell = crate::ui::shell::run(sender.clone(), service.config(), locale, start_hidden);
    sender.send(CommandEvent::Shutdown).ok();
    if core.join().is_err() {
        warn!(stage = "app.core_thread_panicked");
    }
    shell.map(|_| ()).map_err(|error| error.to_string())
}

/// Путь к конфигу для тестов и диагностики.
pub fn config_path(paths: &AppPaths) -> PathBuf {
    paths.config_file.clone()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::config::Config;
    use crate::platform::Platform;

    fn track(platform: Platform, title: &str) -> Track {
        Track {
            title: title.to_string(),
            artist: "Artist".to_string(),
            album: None,
            platform,
            kind: platform.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: format!("session-{title}"),
            source_url: Some("https://open.spotify.com/track/1".to_string()),
            site: Some("open.spotify.com".to_string()),
            source_context: None,
            artwork_url: None,
            position_ms: 1000,
            duration_ms: 200_000,
            paused: false,
            foreground: false,
            live: false,
        }
    }

    #[test]
    fn activity_key_matches_legacy_contract() {
        let view = NowPlayingView::from_track(&track(Platform::Yandex, "Song"), Instant::now());
        assert_eq!(activity_key(&view), "Яндекс Музыка\u{0}Song\u{0}Artist");
    }

    #[test]
    fn hide_activity_targets_the_requested_scope() {
        let mut config = Config::default();
        let view = NowPlayingView::from_track(&track(Platform::Spotify, "Song"), Instant::now());
        hide_activity("track", &view, &mut config);
        assert!(config.hidden_activities.iter().any(|key| key.contains("Song")));
        hide_activity("site", &view, &mut config);
        assert_eq!(config.blocked_domains, vec!["open.spotify.com".to_string()]);
        hide_activity("platform", &view, &mut config);
        assert!(!config.is_platform_enabled(Platform::Spotify));
    }

    #[test]
    fn details_fall_back_to_offline_metadata() {
        let item = track(Platform::VkVideo, "Video");
        let details = details_from(&item, &crate::metadata::providers::ResolvedMetadata::default());
        assert!(details.url.is_some());
    }

    #[test]
    fn update_check_with_invalid_repository_reports_error() {
        let config = Config {
            update_repository: "not a repo".to_string(),
            ..Config::default()
        };
        assert!(check_updates(&config).is_err());
    }

    #[test]
    fn publish_options_follow_config() {
        let config = Config {
            show_paused_track: true,
            show_listen_button: false,
            show_watch_button: true,
            share_actify: false,
            ..Config::default()
        };
        let options = publish_options(&config);
        assert!(options.show_paused);
        assert!(!options.buttons.listen);
        assert!(options.buttons.watch);
        assert!(!options.buttons.share_actify);
    }

    #[test]
    fn config_path_is_exposed() {
        let paths = AppPaths::new(PathBuf::from(r"C:\u\Actify-rs"), PathBuf::from(r"C:\t"));
        assert_eq!(config_path(&paths), PathBuf::from(r"C:\u\Actify-rs\config.json"));
    }
}
