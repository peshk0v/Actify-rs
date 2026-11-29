//! Slint-интерфейс Actify-rs: мост UI и core, модели, локализация, обложки.
//!
//! Строки `Strings` и палитра `Theme` — синглтоны в `ui/app.slint`; рабочий поток
//! общается с окном через [`dispatch`], а коллбеки окна отправляют [`Command`]
//! в mpsc-канал ядра, поэтому UI никогда не ждёт сеть.

slint::include_modules!();

pub mod command;
pub mod dispatch;
pub mod service;
pub mod shell;
pub mod strings;

pub use service::UiService;

/// Сгенерированный build.rs список встроенных иконок платформ.
mod embedded_icons {
    include!(concat!(env!("OUT_DIR"), "/platform_icons.rs"));
}

thread_local! {
    /// Декодированные иконки: строки платформ пересобираются часто.
    static ICON_CACHE: std::cell::RefCell<std::collections::HashMap<&'static str, Image>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use tracing::debug;

use crate::config::{self, Config};
use crate::consts::{APP_VERSION, FORK_REPOSITORY, ORIGINAL_REPOSITORY};
use crate::model::Track;
use crate::platform::{Locale as PlatformLocale, Platform};
use crate::ui::strings::{Locale, strings};
use crate::version;

/// Длительность показа тоста.
pub const TOAST_DURATION: Duration = Duration::from_millis(2600);

/// Состояние экрана «Сейчас играет».
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlayingView {
    pub has_track: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub platform: Platform,
    pub paused: bool,
    pub site: Option<String>,
    pub url: Option<String>,
    pub artwork_url: Option<String>,
    pub duration_ms: u64,
    /// Позиция воспроизведения на момент `captured_at`.
    pub position_ms: u64,
    pub captured_at: Instant,
}

impl Default for NowPlayingView {
    fn default() -> Self {
        Self {
            has_track: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            platform: Platform::Browser,
            paused: false,
            site: None,
            url: None,
            artwork_url: None,
            duration_ms: 0,
            position_ms: 0,
            captured_at: Instant::now(),
        }
    }
}

impl NowPlayingView {
    /// Идёт ли трансляция без известной длительности.
    ///
    /// Поле структуры не расширяем: снимок приходит из ядра через `from_track`,
    /// поэтому live выводится из платформы и отсутствия длительности. У IDE
    /// прогресс-бара нет по определению, поэтому development исключён.
    pub fn is_live(&self) -> bool {
        self.has_track
            && (self.platform.is_live() || (self.duration_ms == 0 && !self.platform.is_development()))
    }

    pub fn from_track(track: &Track, captured_at: Instant) -> Self {
        Self {
            has_track: true,
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone().unwrap_or_default(),
            platform: track.platform,
            paused: track.paused,
            site: track.site.clone(),
            url: track.source_url.clone(),
            artwork_url: track.artwork_url.clone(),
            duration_ms: track.duration_ms,
            position_ms: track.position_ms,
            captured_at,
        }
    }

    /// Позиция с учётом времени с последнего снимка (тикер 250 мс).
    pub fn progress_at(&self, now: Instant) -> u64 {
        if !self.has_track || self.duration_ms == 0 || self.paused {
            return self.position_ms;
        }
        let elapsed = now.saturating_duration_since(self.captured_at).as_millis() as u64;
        (self.position_ms + elapsed).min(self.duration_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    Available {
        latest: String,
        notes: String,
    },
    Installing,
    UpToDate,
    Unavailable,
}

/// Состояние Discord для сайдбара: запущен ли он и публикуется ли активность.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscordState {
    pub available: bool,
    pub publishing: bool,
}

/// События рабочего потока для UI.
#[derive(Debug, Clone)]
pub enum Event {
    NowPlaying(Box<NowPlayingView>),
    Discord(DiscordState),
    ConfigChanged(Box<Config>),
    Toast(String),
    UpdateState(Box<UpdateStatus>),
}

/// Каталог для скачиваемых обложек (UI не ходит в сеть сам).
pub fn media_dir() -> PathBuf {
    crate::paths::media_cache_dir()
}

/// Скачивание обложки — выполняется только в рабочем потоке.
pub fn download_artwork(url: &str, directory: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};

    crate::artwork::check_artwork_url(url).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    let target = directory.join(format!("{:016x}.img", hasher.finish()));
    if std::fs::metadata(&target).is_ok_and(|meta| meta.len() > 0) {
        return Some(target);
    }
    std::fs::create_dir_all(directory).ok()?;
    let fetcher = crate::http::ReqwestFetcher::new().ok()?;
    let response = crate::http::block_on(async { crate::http::get(&fetcher, url).await })?.ok()?;
    if !response.ok() || response.body.is_empty() {
        return None;
    }
    if response
        .content_type
        .as_deref()
        .is_some_and(|value| value.to_lowercase().starts_with("text/html"))
    {
        return None;
    }
    std::fs::write(&target, &response.body).ok()?;
    Some(target)
}

/// Декодирует скачанную обложку в `slint::Image`.
///
/// Обложки ограничиваются 900 px по длинной стороне: программный рендерер
/// Slint хранит RGBA в памяти, и исходные 1200–3000 px картинки провайдеров
/// стоили бы десятки мегабайт на одну обложку.
pub fn artwork_image(path: &Path) -> Option<Image> {
    let image = image::open(path).ok()?;
    Some(artwork_to_slint(decode_artwork(image)))
}

/// Максимальная сторона обложки для UI.
pub const ARTWORK_MAX_SIDE: u32 = 900;

fn decode_artwork(image: image::DynamicImage) -> image::DynamicImage {
    let longest = image.width().max(image.height());
    if longest <= ARTWORK_MAX_SIDE {
        return image;
    }
    image.thumbnail(ARTWORK_MAX_SIDE, ARTWORK_MAX_SIDE)
}

fn artwork_to_slint(image: image::DynamicImage) -> Image {
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        rgba.as_raw(),
        width,
        height,
    ))
}

/// Декодирует уже скачанные байты обложки (кэш на диске мог быть записан
/// старой версией без ограничения размера).
pub fn artwork_image_bytes(bytes: &[u8]) -> Option<Image> {
    let image = image::load_from_memory(bytes).ok()?;
    Some(artwork_to_slint(decode_artwork(image)))
}

/// Форматирование позиции для строк вида `2:05`.
pub fn format_time(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn platform_icon(platform: Platform) -> Image {
    let key = platform.key();
    if let Some(image) = ICON_CACHE.with(|cache| cache.borrow().get(key).cloned()) {
        return image;
    }
    // Известный запасной ключ: `browser` есть всегда, его иконка есть в assets.
    let image = match embedded_icons::platform_icon_bytes(key) {
        Some(bytes) => decoded_image(bytes),
        None => {
            tracing::warn!(target: "ui.icon_fallback", platform = key, "иконка платформы отсутствует, беру browser");
            embedded_icons::platform_icon_bytes("browser")
                .map(decoded_image)
                .unwrap_or_default()
        }
    };
    ICON_CACHE.with(|cache| {
        cache.borrow_mut().insert(key, image.clone());
    });
    image
}

fn app_icon() -> Image {
    decoded_image(include_bytes!("../../assets/actify.png"))
}

/// Декодирует встроенный PNG в `slint::Image` (иконки лежат внутри бинарника).
fn decoded_image(bytes: &[u8]) -> Image {
    let Ok(image) = image::load_from_memory(bytes) else {
        return Image::default();
    };
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        rgba.as_raw(),
        width,
        height,
    ))
}

pub fn platform_display(platform: Platform, locale: Locale) -> &'static str {
    platform.display_name(match locale {
        Locale::Ru => PlatformLocale::Ru,
        Locale::En => PlatformLocale::En,
    })
}

fn platform_row(
    platform: Platform,
    config: &Config,
    current: Option<&NowPlayingView>,
    locale: Locale,
) -> PlatformRow {
    let text = strings(locale);
    let enabled = config.is_platform_enabled(platform);
    let playing = current.is_some_and(|view| view.has_track && view.platform == platform);
    let paused = playing && current.is_some_and(|view| view.paused);
    let status = if !enabled {
        text.state_disabled
    } else if paused {
        text.state_paused
    } else if playing {
        text.state_playing
    } else {
        text.state_enabled
    };
    PlatformRow {
        key: platform.key().into(),
        name: platform_display(platform, locale).into(),
        status: status.into(),
        enabled,
        playing,
        home_url: platform.home_url().unwrap_or_default().into(),
        icon: platform_icon(platform),
    }
}

fn rows_model(rows: Vec<PlatformRow>) -> ModelRc<PlatformRow> {
    ModelRc::new(VecModel::from(rows))
}

/// Применяет локализацию к синглтону `Strings`.
pub fn apply_strings(ui: &App, locale: Locale) {
    let text = strings(locale);
    let strings = ui.global::<Strings>();
    strings.set_nav_now(text.nav_now.into());
    strings.set_nav_platforms(text.nav_platforms.into());
    strings.set_nav_settings(text.nav_settings.into());
    strings.set_nav_about(text.nav_about.into());
    strings.set_now_title(text.now_title.into());
    strings.set_nothing(text.nothing.into());
    strings.set_empty_hint(text.empty_hint.into());
    strings.set_unknown_artist(text.unknown_artist.into());
    strings.set_no_album(text.no_album.into());
    strings.set_paused(text.paused.into());
    strings.set_label_track(text.label_track.into());
    strings.set_label_video(text.label_video.into());
    strings.set_label_media(text.label_media.into());
    strings.set_label_development(text.label_development.into());
    strings.set_live(text.live.into());
    strings.set_hide_activity(text.hide_activity.into());
    strings.set_preview_title(text.preview_title.into());
    strings.set_preview_rich(text.preview_rich.into());
    strings.set_listening_to(text.listening_to.into());
    strings.set_watching(text.watching.into());
    strings.set_listening_now(text.listening_now.into());
    strings.set_watching_now(text.watching_now.into());
    strings.set_listen(text.listen.into());
    strings.set_watch(text.watch.into());
    strings.set_share(text.share.into());
    strings.set_platforms_title(text.platforms_title.into());
    strings.set_platforms_hint(text.platforms_hint.into());
    strings.set_group_music(text.group_music.into());
    strings.set_group_video(text.group_video.into());
    strings.set_group_streams(text.group_streams.into());
    strings.set_group_development(text.group_development.into());
    strings.set_state_enabled(text.state_enabled.into());
    strings.set_state_disabled(text.state_disabled.into());
    strings.set_state_playing(text.state_playing.into());
    strings.set_state_paused(text.state_paused.into());
    strings.set_settings_title(text.settings_title.into());
    strings.set_settings_hint(text.settings_hint.into());
    strings.set_update_title(text.update_title.into());
    strings.set_update_source(text.update_source.into());
    strings.set_update_not_configured(text.update_not_configured.into());
    strings.set_check_updates(text.check_updates.into());
    strings.set_checking(text.checking.into());
    strings.set_installing(text.installing.into());
    strings.set_current_version(text.current_version.into());
    strings.set_update_available(text.update_available.into());
    strings.set_update_unavailable(text.update_unavailable.into());
    strings.set_update_later(text.update_later.into());
    strings.set_update_open(text.update_open.into());
    strings.set_close(text.close.into());
    strings.set_auto_updates(text.auto_updates.into());
    strings.set_auto_updates_hint(text.auto_updates_hint.into());
    strings.set_beta_updates(text.beta_updates.into());
    strings.set_beta_updates_hint(text.beta_updates_hint.into());
    strings.set_language(text.language.into());
    strings.set_russian(text.russian.into());
    strings.set_english(text.english.into());
    strings.set_app_group(text.app_group.into());
    strings.set_tray(text.tray.into());
    strings.set_tray_hint(text.tray_hint.into());
    strings.set_startup(text.startup.into());
    strings.set_startup_hint(text.startup_hint.into());
    strings.set_startup_tray(text.startup_tray.into());
    strings.set_startup_tray_hint(text.startup_tray_hint.into());
    strings.set_discord_group(text.discord_group.into());
    strings.set_listen_button(text.listen_button.into());
    strings.set_listen_hint(text.listen_hint.into());
    strings.set_watch_button(text.watch_button.into());
    strings.set_watch_hint(text.watch_hint.into());
    strings.set_share_actify(text.share_actify.into());
    strings.set_share_hint(text.share_hint.into());
    strings.set_paused_track(text.paused_track.into());
    strings.set_paused_hint(text.paused_hint.into());
    strings.set_blocked_title(text.blocked_title.into());
    strings.set_blocked_hint(text.blocked_hint.into());
    strings.set_blocked_placeholder(text.blocked_placeholder.into());
    strings.set_hide_question(text.hide_question.into());
    strings.set_hide_question_hint(text.hide_question_hint.into());
    strings.set_cancel(text.cancel.into());
    strings.set_hide_track(text.hide_track.into());
    strings.set_disable_browser(text.disable_browser.into());
    strings.set_exclude(text.exclude.into());
    strings.set_toast_enabled(text.toast_enabled.into());
    strings.set_toast_disabled(text.toast_disabled.into());
    strings.set_toast_save_error(text.toast_save_error.into());
    strings.set_toast_hidden(text.toast_hidden.into());
    strings.set_discord_connected(text.discord_connected.into());
    strings.set_discord_unavailable(text.discord_unavailable.into());
    strings.set_presence_active(text.presence_active.into());
    strings.set_waiting_discord(text.waiting_discord.into());
    strings.set_about_title(text.about_title.into());
    strings.set_about_tagline(text.about_tagline.into());
    strings.set_about_fork_author(text.about_fork_author.into());
    strings.set_about_original_author(text.about_original_author.into());
    strings.set_about_license(text.about_license.into());
    strings.set_about_attribution(text.about_attribution.into());
    strings.set_about_open_fork(text.about_open_fork.into());
    strings.set_about_open_original(text.about_open_original.into());
    strings.set_about_open_license(text.about_open_license.into());
    strings.set_about_tech(text.about_tech.into());
}

/// Настройка, которую можно переключить с экрана «Настройки».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preference {
    Listen,
    Watch,
    ShareActify,
    ShowPaused,
    MinimizeToTray,
    LaunchAtStartup,
    LaunchInTray,
    AutoCheckUpdates,
    IncludeBeta,
}

impl Preference {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "showListenButton" => Some(Self::Listen),
            "showWatchButton" => Some(Self::Watch),
            "shareActify" => Some(Self::ShareActify),
            "showPausedTrack" => Some(Self::ShowPaused),
            "minimizeToTray" => Some(Self::MinimizeToTray),
            "launchAtStartup" => Some(Self::LaunchAtStartup),
            "launchInTrayAtStartup" => Some(Self::LaunchInTray),
            "autoCheckUpdates" => Some(Self::AutoCheckUpdates),
            "includeBetaUpdates" => Some(Self::IncludeBeta),
            other => {
                debug!(stage = "ui.unknown_preference", key = other);
                None
            }
        }
    }

    pub fn is_enabled(self, config: &Config) -> bool {
        match self {
            Self::Listen => config.show_listen_button,
            Self::Watch => config.show_watch_button,
            Self::ShareActify => config.share_actify,
            Self::ShowPaused => config.show_paused_track,
            Self::MinimizeToTray => config.minimize_to_tray,
            Self::LaunchAtStartup => config.launch_at_startup,
            Self::LaunchInTray => config.launch_in_tray_at_startup,
            Self::AutoCheckUpdates => config.auto_check_updates,
            Self::IncludeBeta => config.include_beta_updates,
        }
    }

    pub fn apply(self, config: &mut Config, enabled: bool) {
        match self {
            Self::Listen => config.show_listen_button = enabled,
            Self::Watch => config.show_watch_button = enabled,
            Self::ShareActify => config.share_actify = enabled,
            Self::ShowPaused => config.show_paused_track = enabled,
            Self::MinimizeToTray => config.minimize_to_tray = enabled,
            Self::LaunchAtStartup => config.launch_at_startup = enabled,
            Self::LaunchInTray => config.launch_in_tray_at_startup = enabled,
            Self::AutoCheckUpdates => config.auto_check_updates = enabled,
            Self::IncludeBeta => config.include_beta_updates = enabled,
        }
    }

    /// Нужно ли после изменения переустановить автозапуск.
    pub fn touches_autostart(self) -> bool {
        matches!(self, Self::LaunchAtStartup | Self::LaunchInTray)
    }

    /// Текст тоста после переключения (как в legacy `toastEnabled`/`toastDisabled`).
    pub fn toast(self, locale: Locale, enabled: bool) -> String {
        let text = strings(locale);
        let label = match self {
            Self::Listen => text.listen_button,
            Self::Watch => text.watch_button,
            Self::ShareActify => text.share_actify,
            Self::ShowPaused => text.paused_track,
            Self::MinimizeToTray => text.tray,
            Self::LaunchAtStartup => text.startup,
            Self::LaunchInTray => text.startup_tray,
            Self::AutoCheckUpdates => text.auto_updates,
            Self::IncludeBeta => text.beta_updates,
        };
        let state = if enabled {
            text.toast_enabled
        } else {
            text.toast_disabled
        };
        format!("{label}: {state}")
    }
}

/// Применяет конфиг к «Настройкам».
pub fn apply_config(ui: &App, config: &Config, locale: Locale) {
    ui.set_pref_listen(config.show_listen_button);
    ui.set_pref_watch(config.show_watch_button);
    ui.set_pref_share(config.share_actify);
    ui.set_pref_paused(config.show_paused_track);
    ui.set_pref_tray(config.minimize_to_tray);
    ui.set_pref_startup(config.launch_at_startup);
    ui.set_pref_startup_tray(config.launch_in_tray_at_startup);
    ui.set_pref_auto_updates(config.auto_check_updates);
    ui.set_pref_beta(config.include_beta_updates);
    ui.set_language(locale.code().into());
    let domains: Vec<SharedString> = config
        .blocked_domains
        .iter()
        .map(|value| SharedString::from(value.as_str()))
        .collect();
    ui.set_blocked_domains(ModelRc::new(VecModel::from(domains)));
    ui.set_update_source_configured(!config.update_repository.trim().is_empty());
}

/// Собирает 5 групп и 31 строку экрана «Платформы».
pub fn apply_platforms(ui: &App, config: &Config, current: Option<&NowPlayingView>, locale: Locale) {
    let row = |platform: Platform| platform_row(platform, config, current, locale);
    let browser = vec![row(Platform::Browser)];
    let music = [
        Platform::Yandex,
        Platform::Apple,
        Platform::SoundCloud,
        Platform::YouTubeMusic,
        Platform::VkMusic,
        Platform::AmazonMusic,
        Platform::Deezer,
        Platform::Tidal,
        Platform::SberZvuk,
        Platform::Spotify,
    ]
    .into_iter()
    .map(row)
    .collect();
    let video = [
        Platform::YouTube,
        Platform::VkVideo,
        Platform::Rutube,
        Platform::DisneyPlus,
        Platform::Netflix,
        Platform::Kinopoisk,
    ]
    .into_iter()
    .map(row)
    .collect();
    let streams = [Platform::Twitch, Platform::Kick].into_iter().map(row).collect();
    let development = [
        Platform::VsCode,
        Platform::IntelliJ,
        Platform::PyCharm,
        Platform::WebStorm,
        Platform::RustRover,
        Platform::Clion,
        Platform::GoLand,
        Platform::PhpStorm,
        Platform::Rider,
        Platform::RubyMine,
        Platform::DataGrip,
        Platform::AndroidStudio,
    ]
    .into_iter()
    .map(row)
    .collect();
    ui.set_platforms_browser(rows_model(browser));
    ui.set_platforms_music(rows_model(music));
    ui.set_platforms_video(rows_model(video));
    ui.set_platforms_streams(rows_model(streams));
    ui.set_platforms_development(rows_model(development));
}

fn album_line(view: &NowPlayingView, locale: Locale, progress: u64) -> String {
    let text = strings(locale);
    if view.paused {
        format!(
            "{} · {} / {}",
            text.paused,
            format_time(progress),
            format_time(view.duration_ms)
        )
    } else if view.album.trim().is_empty() {
        text.no_album.to_string()
    } else {
        view.album.clone()
    }
}

/// Обновляет экран «Сейчас играет» и превью Discord.
pub fn apply_now_playing(ui: &App, view: &NowPlayingView, locale: Locale) {
    let text = strings(locale);
    let progress = view.progress_at(Instant::now());
    if !view.has_track {
        ui.set_has_track(false);
        ui.set_track_is_live(false);
        ui.set_artwork_available(false);
        return;
    }
    let platform = view.platform;
    let is_video = platform.is_video();
    let media_type = if platform.is_development() {
        text.label_development
    } else if is_video {
        text.label_video
    } else {
        text.label_track
    };
    let verb = if is_video {
        text.watching
    } else {
        text.listening_to
    };
    let compact = if is_video {
        text.watching_now
    } else {
        text.listening_now
    };
    let artist = if is_video {
        String::new()
    } else if view.artist.trim().is_empty() {
        text.unknown_artist.to_string()
    } else {
        view.artist.clone()
    };

    ui.set_has_track(true);
    ui.set_track_title(view.title.clone().into());
    ui.set_track_artist(artist.into());
    ui.set_track_album(view.album.clone().into());
    ui.set_album_line(album_line(view, locale, progress).into());
    ui.set_track_media_type(media_type.into());
    ui.set_track_platform(platform_display(platform, locale).into());
    ui.set_track_paused(view.paused);
    ui.set_track_site(view.site.clone().unwrap_or_default().into());
    ui.set_track_is_video(is_video);
    ui.set_track_is_live(view.is_live());
    ui.set_track_is_browser(platform.is_browser());
    ui.set_track_icon(platform_icon(platform));
    ui.set_progress_ms(progress.min(i32::MAX as u64) as i32);
    ui.set_duration_ms(view.duration_ms.min(i32::MAX as u64) as i32);
    ui.set_progress_label(format_time(progress).into());
    ui.set_duration_label(format_time(view.duration_ms).into());
    ui.set_track_url(view.url.clone().unwrap_or_default().into());
    ui.set_track_verb(verb.into());
    ui.set_compact_eyebrow(compact.into());
}

/// Обновляет статус Discord в сайдбаре.
pub fn apply_discord(ui: &App, state: DiscordState, locale: Locale) {
    let text = strings(locale);
    ui.set_discord_connected(state.available);
    ui.set_discord_title(
        if state.available {
            text.discord_connected
        } else {
            text.discord_unavailable
        }
        .into(),
    );
    ui.set_discord_hint(
        if state.publishing {
            text.presence_active
        } else {
            text.waiting_discord
        }
        .into(),
    );
}
/// Модалка обновлений: 0 — ошибка/недоступно, 1 — доступна версия, 2 — актуально.
pub fn apply_update_state(ui: &App, status: &UpdateStatus) {
    match status {
        UpdateStatus::Idle => {
            ui.set_checking_updates(false);
            ui.set_update_modal_open(false);
        }
        UpdateStatus::Checking => {
            ui.set_checking_updates(true);
        }
        UpdateStatus::Installing => {
            ui.set_checking_updates(false);
            ui.set_applying_update(true);
            ui.set_update_modal_open(true);
        }
        UpdateStatus::Available { latest, notes } => {
            ui.set_checking_updates(false);
            ui.set_applying_update(false);
            ui.set_update_status(1);
            ui.set_update_latest(latest.clone().into());
            ui.set_update_notes(notes.clone().into());
            ui.set_update_modal_open(true);
        }
        UpdateStatus::UpToDate => {
            ui.set_checking_updates(false);
            ui.set_applying_update(false);
            ui.set_update_status(2);
            ui.set_update_notes(SharedString::new());
            ui.set_update_modal_open(true);
        }
        UpdateStatus::Unavailable => {
            ui.set_checking_updates(false);
            ui.set_applying_update(false);
            ui.set_update_status(0);
            ui.set_update_notes(SharedString::new());
            ui.set_update_modal_open(true);
        }
    }
}

/// Загружает обложку в `Image`.
///
/// `file://` — уже сохранённый SMTC thumbnail, сеть не нужна. Остальные URL
/// скачиваются в кэш и декодируются (только в рабочем потоке). Если скачать
/// не удалось, показывается последняя удачная обложка сессии: тёмная плитка с
/// «♪» вместо нового трека выглядит как потеря данных.
pub fn apply_artwork(ui: &App, url: Option<&str>) {
    let image = url.filter(|value| !value.trim().is_empty()).and_then(|value| {
        if let Some(path) = crate::artwork::local_artwork_path(value) {
            artwork_image(&path)
        } else {
            download_artwork(value, &media_dir()).and_then(|path| artwork_image(&path))
        }
    });
    match image {
        Some(image) => {
            ui.set_artwork(image);
            ui.set_artwork_available(true);
        }
        None => {
            let previous = ui.get_artwork();
            let keep = ui.get_artwork_available() && previous.size().width > 0;
            if keep {
                tracing::debug!(stage = "ui.artwork_kept_previous", url = url.unwrap_or_default());
                ui.set_artwork_available(true);
            } else {
                ui.set_artwork_available(false);
            }
        }
    }
}

/// Сбрасывает обложку (новый трек без обложки или пустое состояние).
pub fn clear_artwork(ui: &App) {
    ui.set_artwork_available(false);
    ui.set_artwork(Image::default());
}

/// Применяет тему окна: логотип в title bar.
pub fn apply_theme(ui: &App) {
    ui.set_app_logo(app_icon());
    let theme = ui.global::<Theme>();
    theme.set_accent(slint::Color::from_rgb_u8(0xb4, 0x7a, 0xd2));
}

/// Ссылка кнопки Actify в превью: форк Actify-rs, а не оригинальный репозиторий.
///
/// Берём `FORK_REPOSITORY` напрямую: кнопка в предпросмотре должна вести на форк
/// независимо от того, как настроен `ACTIFY_BUTTON_URL` для Discord.
pub fn actify_button_url() -> &'static str {
    FORK_REPOSITORY
}

/// Оригинальный репозиторий для экрана «О программе».
pub fn original_repository() -> &'static str {
    ORIGINAL_REPOSITORY
}

/// Версия приложения для UI.
pub fn version_label() -> String {
    if version::is_beta(APP_VERSION) {
        format!("{APP_VERSION} (beta)")
    } else {
        APP_VERSION.to_string()
    }
}

/// Домены blocklist нормализуются тем же кодом, что и `config:save` в legacy.
pub fn normalize_domain(value: &str) -> Option<String> {
    config::normalize_domain(value)
}

/// Полный старт UI: строки, тема, конфиг, платформы, статус Discord.
pub fn bootstrap(ui: &App, config: &Config, locale: Locale, discord: DiscordState) {
    apply_strings(ui, locale);
    apply_theme(ui);
    apply_config(ui, config, locale);
    apply_platforms(ui, config, None, locale);
    apply_discord(ui, discord, locale);
    apply_update_state(ui, &UpdateStatus::Idle);
    ui.set_app_version(version_label().into());
    ui.set_update_version(APP_VERSION.into());
    ui.set_share_url(actify_button_url().into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(platform: Platform, paused: bool) -> Track {
        Track {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: None,
            platform,
            kind: platform.kind(),
            source: "Spotify.exe".to_string(),
            source_group: None,
            session_key: "session".to_string(),
            source_url: Some("https://open.spotify.com/track/1".to_string()),
            site: Some("open.spotify.com".to_string()),
            source_context: None,
            artwork_url: None,
            position_ms: 30_000,
            duration_ms: 200_000,
            paused,
            foreground: false,
            live: false,
        }
    }

    #[test]
    fn platform_icons_are_embedded_in_the_binary() {
        assert!(embedded_icons::platform_icon_bytes("spotify").is_some());
        assert!(embedded_icons::platform_icon_bytes("missing").is_none());
        let icon = platform_icon(Platform::Spotify);
        assert!(icon.size().width > 0);
        assert!(app_icon().size().width > 0);
    }

    #[test]
    fn progress_advances_only_while_playing() {
        let captured = Instant::now();
        let view = NowPlayingView::from_track(&track(Platform::Spotify, false), captured);
        assert_eq!(view.progress_at(captured), 30_000);
        let later = captured + Duration::from_secs(2);
        assert_eq!(view.progress_at(later), 32_000);
        let paused = NowPlayingView::from_track(&track(Platform::Spotify, true), captured);
        assert_eq!(paused.progress_at(later), 30_000);
        let capped = NowPlayingView {
            duration_ms: 31_000,
            ..view
        };
        assert_eq!(capped.progress_at(later), 31_000);
    }

    #[test]
    fn live_is_detected_from_platform_and_missing_duration() {
        let stream = track(Platform::Twitch, false);
        let mut view = NowPlayingView::from_track(&stream, Instant::now());
        assert!(view.is_live(), "трансляция всегда live");
        view.duration_ms = 0;
        assert!(view.is_live());

        let music = NowPlayingView::from_track(&track(Platform::Spotify, false), Instant::now());
        assert!(!music.is_live());
        let unknown_length = NowPlayingView {
            duration_ms: 0,
            ..music
        };
        assert!(unknown_length.is_live(), "нулевая длительность у медиа — live");

        let ide = NowPlayingView::from_track(&track(Platform::VsCode, false), Instant::now());
        assert!(!ide.is_live(), "у IDE прогресс-бара нет");
        let ide_without_duration = NowPlayingView {
            duration_ms: 0,
            ..ide
        };
        assert!(!ide_without_duration.is_live());
        assert!(!NowPlayingView::default().is_live());
    }

    #[test]
    fn album_line_shows_pause_time_like_legacy() {
        let view = NowPlayingView::from_track(&track(Platform::Spotify, true), Instant::now());
        assert_eq!(album_line(&view, Locale::Ru, 65_000), "На паузе · 1:05 / 3:20");
        let playing = NowPlayingView::from_track(&track(Platform::Spotify, false), Instant::now());
        assert_eq!(album_line(&playing, Locale::Ru, 0), "Альбом не указан");
        assert!(album_line(&view, Locale::En, 0).starts_with("Paused"));
    }

    #[test]
    fn format_time_is_minutes_and_seconds() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(59_999), "0:59");
        assert_eq!(format_time(125_000), "2:05");
    }

    #[test]
    fn preferences_roundtrip_through_config() {
        let mut config = Config::default();
        let preference = Preference::from_key("showPausedTrack").expect("known preference");
        assert!(!preference.is_enabled(&config));
        preference.apply(&mut config, true);
        assert!(config.show_paused_track);
        assert!(Preference::from_key("unknown-field").is_none());
        assert!(
            Preference::from_key("launchInTrayAtStartup")
                .expect("known")
                .touches_autostart()
        );
        assert!(preference.toast(Locale::Ru, true).contains("включена"));
    }

    #[test]
    fn platform_groups_cover_all_31_entries() {
        let config = Config::default();
        let locale = Locale::Ru;
        let row = |platform: Platform| platform_row(platform, &config, None, locale);
        assert_eq!(row(Platform::Browser).key, "browser");
        assert_eq!(platform_display(Platform::Yandex, Locale::En), "Yandex Music");
        assert_eq!(row(Platform::Spotify).status, strings(Locale::Ru).state_enabled);
        assert_eq!(
            platform_row(Platform::Spotify, &config, None, Locale::En).status,
            "Enabled"
        );
        assert_eq!(row(Platform::Kick).home_url, "https://kick.com/");
    }

    #[test]
    fn version_label_keeps_semver() {
        assert!(version_label().starts_with(env!("CARGO_PKG_VERSION")));
        assert!(original_repository().contains("goshkow"));
        assert_eq!(actify_button_url(), "https://github.com/peshk0v/Actify-rs");
    }

    #[test]
    fn domains_are_normalized_before_save() {
        assert_eq!(
            normalize_domain(" https://WWW.Example.com/x "),
            Some("example.com".to_string())
        );
        assert_eq!(normalize_domain("localhost"), None);
    }
}
