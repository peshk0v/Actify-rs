use std::time::Duration;

pub const APP_NAME: &str = "Actify-rs";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_DESCRIPTION: &str = "Actify-rs — native Rust rework of Actify by goshkow";
pub const APP_LICENSE: &str = "MIT";

pub const ORIGINAL_AUTHOR: &str = "goshkow";
pub const ORIGINAL_REPOSITORY: &str = "https://github.com/goshkow/Actify";
pub const FORK_AUTHOR: &str = "peshk0v";
pub const FORK_REPOSITORY: &str = "https://github.com/peshk0v/Actify-rs";
pub const ATTRIBUTION: &str =
    "Actify-rs is a Rust rework of Actify by goshkow, distributed under the MIT License.";

pub const SINGLE_INSTANCE_MUTEX: &str = "Local\\ActifyRs";

pub const SMTC_POLL_INTERVAL: Duration = Duration::from_millis(350);
pub const SMTC_STALL_TIMEOUT: Duration = Duration::from_secs(5);
pub const SMTC_RESTART_COOLDOWN: Duration = Duration::from_secs(60);
/// Максимальное время одного тика чтения SMTC (TryGetMediaPropertiesAsync,
/// thumbnail). Зависший плеер не должен блокировать поллер навсегда.
pub const SMTC_READ_TIMEOUT: Duration = Duration::from_secs(3);
/// Шаг супервизора ридера: как часто проверять stop и живость тика.
pub const SMTC_SUPERVISOR_STEP: Duration = Duration::from_millis(250);
/// Backoff перезапуска ридера: 2, 4, 8, 16, 30 с.
pub const SMTC_RESTART_BASE: Duration = Duration::from_secs(2);
pub const SMTC_RESTART_MAX: Duration = Duration::from_secs(30);

pub const RESOLVER_TICK: Duration = Duration::from_millis(500);
pub const PRESENCE_TICK: Duration = Duration::from_millis(200);
pub const PRESENCE_MISSING_GRACE: Duration = Duration::from_secs(30);
pub const PAUSED_AUTO_CLEAR: Duration = Duration::from_secs(60);
pub const PRESENCE_RETRY_DELAYS: [Duration; 5] = [
    Duration::from_millis(350),
    Duration::from_millis(900),
    Duration::from_millis(1800),
    Duration::from_millis(3500),
    Duration::from_millis(6000),
];
pub const DISCORD_RECONNECT_INTERVAL: Duration = Duration::from_secs(5);
pub const DISCORD_PIPE_COUNT: u8 = 10;

pub const IPC_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
pub const IPC_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
pub const IPC_POLL_INTERVAL: Duration = Duration::from_millis(20);
pub const IPC_MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
pub const IPC_READ_CHUNK_BYTES: usize = 16 * 1024;
pub const IPC_MAX_BUFFER_BYTES: usize = 4 * 1024 * 1024;

pub const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(20);
pub const RATE_LIMIT_UPDATES: u32 = 5;

pub const ACTIVITY_URL_MAX_CHARS: usize = 512;
pub const MAX_BUTTONS: usize = 2;

pub const LOG_MAX_BYTES: u64 = 8 * 1024 * 1024;
pub const LOG_KEEP_NUMERATOR: u64 = 3;
pub const LOG_KEEP_DENOMINATOR: u64 = 4;

pub const DEFAULT_UPDATE_REPOSITORY: &str = "peshk0v/Actify-rs";
/// Репозиторий оригинала: старые конфиги указывали на него, но обновлять нужно форк.
pub const LEGACY_UPDATE_REPOSITORY: &str = "goshkow/Actify";
/// Кнопка «Actify» в активности Discord ведёт на форк, а не на оригинал: у форка
/// свой набор релизов и свой README с атрибуцией.
pub const ACTIFY_BUTTON_URL: &str = FORK_REPOSITORY;
/// Подпись кнопки Actify в Discord.
pub const ACTIFY_BUTTON_LABEL: &str = "Actify-rs";

pub const FALLBACK_TITLE: &str = "Без названия";
pub const FALLBACK_ARTIST: &str = "Неизвестный исполнитель";
pub const FALLBACK_ACTIVITY_STATE: &str = "Медиа";
pub const PAUSED_LABEL: &str = "На паузе";
pub const LISTEN_LABEL: &str = "Слушать";
pub const WATCH_LABEL: &str = "Смотреть";
