use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use thiserror::Error;
use tracing::debug;

use crate::consts::{
    DISCORD_PIPE_COUNT, IPC_HANDSHAKE_TIMEOUT, IPC_MAX_BUFFER_BYTES, IPC_MAX_FRAME_BYTES, IPC_POLL_INTERVAL,
    IPC_READ_CHUNK_BYTES, IPC_REQUEST_TIMEOUT,
};

pub const OPCODE_HANDSHAKE: u32 = 0;
pub const OPCODE_FRAME: u32 = 1;
pub const OPCODE_CLOSE: u32 = 2;
pub const OPCODE_PING: u32 = 3;
pub const OPCODE_PONG: u32 = 4;

pub const DEFAULT_PIPE_PREFIX: &str = r"\\.\pipe\discord-ipc-";

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("Discord не запущен: ни один канал pipe discord-ipc-0..9 не открыт")]
    NotRunning,
    #[error("ошибка канала Discord: {0}")]
    Io(#[from] io::Error),
    #[error("Discord отклонил подключение: {0}")]
    Rejected(String),
    #[error("нарушен протокол Discord: {0}")]
    Protocol(String),
    #[error("таймаут ожидания ответа Discord")]
    Timeout,
    #[error("соединение с Discord закрыто")]
    Closed,
    #[error("ошибка сериализации JSON: {0}")]
    Json(#[from] serde_json::Error),
}

pub trait PipeTransport: Send {
    fn write_frame(&mut self, opcode: u32, payload: &[u8]) -> io::Result<()>;
    fn read_available(&mut self) -> io::Result<Vec<(u32, Vec<u8>)>>;
    fn is_open(&self) -> bool;
}

pub struct NamedPipe {
    file: std::fs::File,
    path: PathBuf,
    buffer: Vec<u8>,
    open: bool,
}

impl NamedPipe {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
            buffer: Vec::new(),
            open: true,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn drain_available(&mut self) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;

        use ::windows::Win32::Foundation::HANDLE;
        use ::windows::Win32::System::Pipes::PeekNamedPipe;

        loop {
            let handle = HANDLE(self.file.as_raw_handle());
            let mut available: u32 = 0;
            if let Err(error) = unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut available), None) } {
                self.open = false;
                return Err(io::Error::other(format!("PeekNamedPipe: {error}")));
            }
            if available == 0 {
                return Ok(());
            }
            let chunk_len = available.min(IPC_READ_CHUNK_BYTES as u32) as usize;
            let mut chunk = vec![0u8; chunk_len];
            match self.file.read(&mut chunk) {
                Ok(0) => {
                    self.open = false;
                    return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
                }
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => {
                    self.open = false;
                    return Err(error);
                }
            }
            if self.buffer.len() > IPC_MAX_BUFFER_BYTES {
                return Err(io::Error::other("буфер Discord переполнен"));
            }
        }
    }
}

impl PipeTransport for NamedPipe {
    fn write_frame(&mut self, opcode: u32, payload: &[u8]) -> io::Result<()> {
        let frame = encode_frame(opcode, payload);
        self.file.write_all(&frame)?;
        self.file.flush()
    }

    fn read_available(&mut self) -> io::Result<Vec<(u32, Vec<u8>)>> {
        self.drain_available()?;
        decode_frames(&mut self.buffer).map_err(io::Error::other)
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

pub fn encode_frame(opcode: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 8);
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    frame
}

pub fn decode_frames(buffer: &mut Vec<u8>) -> Result<Vec<(u32, Vec<u8>)>, IpcError> {
    let mut frames = Vec::new();
    let mut consumed = 0usize;
    while buffer.len() >= consumed + 8 {
        let opcode = u32::from_le_bytes([
            buffer[consumed],
            buffer[consumed + 1],
            buffer[consumed + 2],
            buffer[consumed + 3],
        ]);
        let length = u32::from_le_bytes([
            buffer[consumed + 4],
            buffer[consumed + 5],
            buffer[consumed + 6],
            buffer[consumed + 7],
        ]) as usize;
        if length > IPC_MAX_FRAME_BYTES {
            return Err(IpcError::Protocol(format!(
                "кадр объявил {length} байт, лимит {IPC_MAX_FRAME_BYTES}"
            )));
        }
        let end = consumed + 8 + length;
        if buffer.len() < end {
            break;
        }
        frames.push((opcode, buffer[consumed + 8..end].to_vec()));
        consumed = end;
    }
    if consumed > 0 {
        buffer.drain(..consumed);
    }
    Ok(frames)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcEvent {
    Ready { user: Option<String> },
    Ack { nonce: String },
    Error { nonce: Option<String>, message: String },
    Closed,
    Ignored,
}

fn parse_frame(payload: &[u8]) -> IpcEvent {
    let Ok(value) = serde_json::from_slice::<Value>(payload) else {
        return IpcEvent::Ignored;
    };
    let event = value.get("evt").and_then(Value::as_str).unwrap_or_default();
    let nonce = value.get("nonce").and_then(Value::as_str).map(str::to_string);
    match event {
        "READY" => IpcEvent::Ready {
            user: value
                .pointer("/data/user/username")
                .and_then(Value::as_str)
                .map(str::to_string),
        },
        "ERROR" => IpcEvent::Error {
            nonce,
            message: value
                .pointer("/data/message")
                .and_then(Value::as_str)
                .unwrap_or("неизвестная ошибка Discord")
                .to_string(),
        },
        _ => match nonce {
            Some(nonce) => IpcEvent::Ack { nonce },
            None => IpcEvent::Ignored,
        },
    }
}

pub struct DiscordIpc {
    transport: Box<dyn PipeTransport>,
    client_id: String,
    pipe_name: String,
}

impl DiscordIpc {
    pub fn connect(client_id: &str) -> Result<Self, IpcError> {
        Self::connect_with_prefix(client_id, DEFAULT_PIPE_PREFIX, IPC_HANDSHAKE_TIMEOUT)
    }

    pub fn connect_with_prefix(client_id: &str, prefix: &str, timeout: Duration) -> Result<Self, IpcError> {
        let mut last_error: Option<IpcError> = None;
        for index in 0..DISCORD_PIPE_COUNT {
            let pipe_name = format!("{prefix}{index}");
            let pipe = match NamedPipe::open(Path::new(&pipe_name)) {
                Ok(pipe) => pipe,
                Err(error) => {
                    last_error = Some(IpcError::Io(error));
                    continue;
                }
            };
            let mut client = Self {
                transport: Box::new(pipe),
                client_id: client_id.to_string(),
                pipe_name,
            };
            match client.handshake(timeout) {
                Ok(()) => return Ok(client),
                Err(error) => {
                    debug!(stage = "discord.handshake_failed", pipe = %client.pipe_name, error = %error);
                    last_error = Some(error);
                }
            }
        }
        match last_error {
            Some(IpcError::Io(_)) | None => Err(IpcError::NotRunning),
            Some(error) => Err(error),
        }
    }

    pub fn from_transport(transport: Box<dyn PipeTransport>, client_id: &str, pipe_name: &str) -> Self {
        Self {
            transport,
            client_id: client_id.to_string(),
            pipe_name: pipe_name.to_string(),
        }
    }

    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub fn is_open(&self) -> bool {
        self.transport.is_open()
    }

    pub fn ping(&mut self) -> Result<(), IpcError> {
        self.transport.write_frame(OPCODE_PING, &[])?;
        Ok(())
    }

    fn handshake(&mut self, timeout: Duration) -> Result<(), IpcError> {
        let payload = serde_json::to_vec(&json!({
            "v": 1,
            "client_id": self.client_id,
        }))?;
        self.transport.write_frame(OPCODE_HANDSHAKE, &payload)?;
        let deadline = Instant::now() + timeout;
        loop {
            for event in self.poll()? {
                match event {
                    IpcEvent::Ready { user } => {
                        debug!(
                            stage = "discord.ready",
                            user = user.as_deref().unwrap_or_default(),
                            pipe = %self.pipe_name
                        );
                        return Ok(());
                    }
                    IpcEvent::Error { message, .. } => return Err(IpcError::Rejected(message)),
                    IpcEvent::Closed => return Err(IpcError::Closed),
                    _ => {}
                }
            }
            if Instant::now() >= deadline {
                return Err(IpcError::Timeout);
            }
            std::thread::sleep(IPC_POLL_INTERVAL);
        }
    }

    pub fn poll(&mut self) -> Result<Vec<IpcEvent>, IpcError> {
        let frames = self.transport.read_available()?;
        let mut events = Vec::with_capacity(frames.len());
        for (opcode, payload) in frames {
            match opcode {
                OPCODE_PING => {
                    self.transport.write_frame(OPCODE_PONG, &payload)?;
                    events.push(IpcEvent::Ignored);
                }
                OPCODE_CLOSE => events.push(IpcEvent::Closed),
                OPCODE_FRAME => events.push(parse_frame(&payload)),
                _ => events.push(IpcEvent::Ignored),
            }
        }
        Ok(events)
    }

    pub fn set_activity(&mut self, activity: &Value) -> Result<(), IpcError> {
        let nonce = next_nonce();
        let payload = serde_json::to_vec(&json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": nonce,
        }))?;
        self.transport.write_frame(OPCODE_FRAME, &payload)?;
        self.wait_ack(&nonce, IPC_REQUEST_TIMEOUT)
    }

    pub fn clear_activity(&mut self) -> Result<(), IpcError> {
        let nonce = next_nonce();
        let payload = serde_json::to_vec(&json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id() },
            "nonce": nonce,
        }))?;
        self.transport.write_frame(OPCODE_FRAME, &payload)?;
        self.wait_ack(&nonce, IPC_REQUEST_TIMEOUT)
    }

    fn wait_ack(&mut self, nonce: &str, timeout: Duration) -> Result<(), IpcError> {
        let deadline = Instant::now() + timeout;
        loop {
            for event in self.poll()? {
                match event {
                    IpcEvent::Ack { nonce: ack } if ack == nonce => return Ok(()),
                    IpcEvent::Error {
                        nonce: Some(failed),
                        message,
                    } if failed == nonce => return Err(IpcError::Rejected(message)),
                    IpcEvent::Error { message, .. } => return Err(IpcError::Rejected(message)),
                    IpcEvent::Closed => return Err(IpcError::Closed),
                    _ => {}
                }
            }
            if Instant::now() >= deadline {
                return Err(IpcError::Timeout);
            }
            std::thread::sleep(IPC_POLL_INTERVAL);
        }
    }
}

fn next_nonce() -> String {
    let counter = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{counter}", crate::model::now_unix_ms())
}

pub fn available_pipe(prefix: &str) -> Option<u8> {
    (0..DISCORD_PIPE_COUNT).find(|index| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!("{prefix}{index}"))
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct MockPipe {
        inbound: Vec<(u32, Vec<u8>)>,
        outbound: Vec<(u32, Vec<u8>)>,
        open: bool,
    }

    impl MockPipe {
        fn new(inbound: Vec<(u32, Vec<u8>)>) -> Self {
            Self {
                inbound,
                outbound: Vec::new(),
                open: true,
            }
        }
    }

    impl PipeTransport for MockPipe {
        fn write_frame(&mut self, opcode: u32, payload: &[u8]) -> io::Result<()> {
            self.outbound.push((opcode, payload.to_vec()));
            Ok(())
        }

        fn read_available(&mut self) -> io::Result<Vec<(u32, Vec<u8>)>> {
            Ok(std::mem::take(&mut self.inbound))
        }

        fn is_open(&self) -> bool {
            self.open
        }
    }

    fn frame(value: Value) -> (u32, Vec<u8>) {
        (OPCODE_FRAME, serde_json::to_vec(&value).expect("json"))
    }

    #[test]
    fn frame_codec_roundtrip() {
        let encoded = encode_frame(OPCODE_HANDSHAKE, b"abc");
        assert_eq!(&encoded[..4], &[0, 0, 0, 0]);
        assert_eq!(&encoded[4..8], &[3, 0, 0, 0]);
        assert_eq!(&encoded[8..], b"abc");
        let mut buffer = encoded;
        let frames = decode_frames(&mut buffer).expect("decode");
        assert_eq!(frames, vec![(OPCODE_HANDSHAKE, b"abc".to_vec())]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn partial_frames_are_kept_in_buffer() {
        let encoded = encode_frame(OPCODE_FRAME, b"hello world");
        let mut buffer = encoded[..10].to_vec();
        assert!(decode_frames(&mut buffer).expect("decode").is_empty());
        assert_eq!(buffer.len(), 10);
        buffer.extend_from_slice(&encoded[10..]);
        let frames = decode_frames(&mut buffer).expect("decode");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, b"hello world".to_vec());
        assert!(buffer.is_empty());
    }

    #[test]
    fn oversized_frame_is_rejected() {
        let mut buffer = Vec::new();
        buffer.extend_from_slice(&OPCODE_FRAME.to_le_bytes());
        buffer.extend_from_slice(&(u32::MAX).to_le_bytes());
        assert!(matches!(decode_frames(&mut buffer), Err(IpcError::Protocol(_))));
    }

    #[test]
    fn handshake_completes_on_ready_event() {
        let ready = frame(json!({
            "cmd": "DISPATCH",
            "evt": "READY",
            "data": { "v": 1, "user": { "username": "peshk0v" } }
        }));
        let mut client = DiscordIpc::from_transport(Box::new(MockPipe::new(vec![ready])), "1", "test");
        client.handshake(Duration::from_millis(50)).expect("handshake");
        assert!(client.is_open());
    }

    #[test]
    fn handshake_reports_rejection() {
        let rejected = frame(json!({
            "cmd": "DISPATCH",
            "evt": "ERROR",
            "data": { "message": "invalid client id" }
        }));
        let mut client = DiscordIpc::from_transport(Box::new(MockPipe::new(vec![rejected])), "1", "test");
        assert!(matches!(
            client.handshake(Duration::from_millis(50)),
            Err(IpcError::Rejected(_))
        ));
    }

    #[test]
    fn set_activity_waits_for_matching_ack() {
        let ack = frame(json!({ "cmd": "SET_ACTIVITY", "evt": null, "nonce": "n1", "data": {} }));
        let mut client = DiscordIpc::from_transport(Box::new(MockPipe::new(vec![ack])), "1", "test");
        client.wait_ack("n1", Duration::from_millis(200)).expect("ack");
        assert!(matches!(
            client.wait_ack("other", Duration::from_millis(10)),
            Err(IpcError::Timeout)
        ));
    }

    #[test]
    fn ping_frames_get_pong_responses() {
        let ping = (OPCODE_PING, b"payload".to_vec());
        let mut client = DiscordIpc::from_transport(Box::new(MockPipe::new(vec![ping])), "1", "test");
        let events = client.poll().expect("poll");
        assert_eq!(events, vec![IpcEvent::Ignored]);
    }
}
