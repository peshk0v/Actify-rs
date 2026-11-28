pub mod ipc;
pub mod manager;
pub mod payload;
pub mod rate_limit;
pub mod rules;

pub use ipc::{DiscordIpc as IpcClient, IpcError, available_pipe};
pub use manager::{
    Connector, DiscordStatus, DiscordTransport, Outcome, PresenceManager, PublishOptions, default_connector,
};
pub use payload::{
    Activity, ActivityAssets, ActivityButton, ActivityTimestamps, ButtonPolicy, PresenceInput,
    build_activity, build_activity_value, build_clear_payload, format_presence_time, safe_activity_url,
};
