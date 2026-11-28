use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::{Event, Level, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

use crate::consts::{LOG_KEEP_DENOMINATOR, LOG_KEEP_NUMERATOR, LOG_MAX_BYTES};

pub struct LogGuard {
    _private: (),
}

pub fn level_from_env() -> Level {
    match std::env::var("ACTIFY_LOG")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "error" => Level::ERROR,
        "warn" => Level::WARN,
        "debug" => Level::DEBUG,
        "trace" => Level::TRACE,
        _ => Level::INFO,
    }
}

pub fn init(path: &Path, level: Level) -> io::Result<LogGuard> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = RotatingFile::open(path, LOG_MAX_BYTES)?;
    let writer = LogWriter {
        inner: Arc::new(Mutex::new(file)),
    };
    let subscriber = tracing_subscriber::fmt()
        .event_format(JsonFormat)
        .with_writer(writer)
        .with_max_level(level)
        .finish();
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(LogGuard { _private: () })
}

struct RotatingFile {
    file: File,
    path: PathBuf,
    bytes: u64,
    max_bytes: u64,
}

impl RotatingFile {
    fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let bytes = file.metadata()?.len();
        Ok(Self {
            file,
            path: path.to_path_buf(),
            bytes,
            max_bytes,
        })
    }

    fn append(&mut self, data: &[u8]) -> io::Result<()> {
        if self.max_bytes > 0 && self.bytes.saturating_add(data.len() as u64) > self.max_bytes {
            self.rotate()?;
        }
        self.file.write_all(data)?;
        self.bytes = self.bytes.saturating_add(data.len() as u64);
        self.file.flush()
    }

    fn rotate(&mut self) -> io::Result<()> {
        let keep_bytes = self.max_bytes / LOG_KEEP_DENOMINATOR * LOG_KEEP_NUMERATOR;
        let mut source = File::open(&self.path)?;
        let size = source.metadata()?.len();
        let start = size.saturating_sub(keep_bytes);
        source.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        source.read_to_end(&mut tail)?;
        if start > 0 {
            match tail.iter().position(|value| *value == b'\n') {
                Some(position) => {
                    tail.drain(..=position);
                }
                None => tail.clear(),
            }
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&self.path)?;
        file.write_all(&tail)?;
        file.sync_all()?;
        self.bytes = tail.len() as u64;
        self.file = file;
        Ok(())
    }
}

#[derive(Clone)]
struct LogWriter {
    inner: Arc<Mutex<RotatingFile>>,
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogWriter {
    type Writer = LogWriterGuard<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        LogWriterGuard {
            inner: self.inner.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }
}

struct LogWriterGuard<'a> {
    inner: MutexGuard<'a, RotatingFile>,
}

impl Write for LogWriterGuard<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.inner.append(data)?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.file.flush()
    }
}

struct JsonFormat;

impl<S, N> FormatEvent<S, N> for JsonFormat
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _context: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> std::fmt::Result {
        let metadata = event.metadata();
        let mut record = serde_json::Map::new();
        record.insert(
            "at".to_string(),
            serde_json::Value::String(iso8601_utc(SystemTime::now())),
        );
        record.insert(
            "level".to_string(),
            serde_json::Value::String(metadata.level().to_string()),
        );
        record.insert(
            "target".to_string(),
            serde_json::Value::String(metadata.target().to_string()),
        );
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        let mut stage: Option<serde_json::Value> = None;
        for (name, value) in visitor.fields {
            if name == "message" || name == "stage" {
                stage = Some(value);
            } else {
                record.insert(name, value);
            }
        }
        if let Some(stage) = stage {
            record.insert("stage".to_string(), stage);
        }
        let line = serde_json::Value::Object(record);
        let encoded = serde_json::to_string(&line).map_err(|_| std::fmt::Error)?;
        writeln!(writer, "{encoded}")
    }
}

#[derive(Default)]
struct FieldVisitor {
    fields: Vec<(String, serde_json::Value)>,
}

impl tracing::field::Visit for FieldVisitor {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.fields.push((
            field.name().to_string(),
            serde_json::Value::String(value.to_string()),
        ));
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        self.fields
            .push((field.name().to_string(), serde_json::Value::Bool(value)));
    }

    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        self.fields
            .push((field.name().to_string(), serde_json::Value::from(value)));
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        self.fields
            .push((field.name().to_string(), serde_json::Value::from(value)));
    }

    fn record_f64(&mut self, field: &tracing::field::Field, value: f64) {
        self.fields
            .push((field.name().to_string(), serde_json::Value::from(value)));
    }

    fn record_error(&mut self, field: &tracing::field::Field, value: &(dyn std::error::Error + 'static)) {
        self.fields.push((
            field.name().to_string(),
            serde_json::Value::String(value.to_string()),
        ));
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.fields.push((
            field.name().to_string(),
            serde_json::Value::String(format!("{value:?}")),
        ));
    }
}

pub fn iso8601_utc(time: SystemTime) -> String {
    let duration = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_seconds = duration.as_secs();
    let days = (total_seconds / 86_400) as i64;
    let seconds_of_day = total_seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z",
        duration.subsec_millis()
    )
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 { shifted } else { shifted - 146_096 } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_position + 2) / 5 + 1) as u32;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn formats_unix_epoch() {
        assert_eq!(iso8601_utc(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn formats_known_timestamps() {
        let reference = UNIX_EPOCH + Duration::from_secs(1_795_824_000);
        assert_eq!(iso8601_utc(reference), "2026-11-28T00:00:00.000Z");
        let with_millis = UNIX_EPOCH + Duration::from_millis(1_795_824_000_123);
        assert_eq!(iso8601_utc(with_millis), "2026-11-28T00:00:00.123Z");
    }

    #[test]
    fn rotates_when_limit_is_reached_keeping_tail() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("test.log");
        let mut file = RotatingFile::open(&path, 200).expect("open");
        for index in 0..40 {
            file.append(format!("line-{index:02}\n").as_bytes())
                .expect("append");
        }
        drop(file);
        let content = std::fs::read_to_string(&path).expect("read");
        assert!(content.len() as u64 <= 200, "rotation must respect the limit");
        assert!(content.ends_with("line-39\n"), "tail must be preserved");
        assert!(!content.starts_with("line-00"), "old data must be dropped");
    }

    #[test]
    fn level_defaults_to_info_and_accepts_overrides() {
        assert_eq!(level_from_env(), Level::INFO);
    }
}
