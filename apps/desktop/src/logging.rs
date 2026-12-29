//! Bounded rolling file logging and panic hook built on `tracing`.
//!
//! Writes strictly bounded log files (`rikka.log` + `rikka.prev.log`, max 10 MiB each)
//! inside the application data directory with zero background threads or idle disk I/O.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;
const ACTIVE_LOG: &str = "rikka.log";
const PREV_LOG: &str = "rikka.prev.log";

static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();
static WRITER: OnceLock<Mutex<BoundedLogWriter>> = OnceLock::new();

fn log_directory() -> Option<PathBuf> {
    let root = dirs::data_local_dir()?;
    Some(root.join(rikka_session::application_id()).join("logs"))
}

fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

struct BoundedLogWriter {
    dir: PathBuf,
    max_bytes: u64,
    size: u64,
    file: Option<File>,
}

impl BoundedLogWriter {
    fn new(dir: PathBuf, max_bytes: u64) -> Self {
        let mut writer = Self {
            dir,
            max_bytes,
            size: 0,
            file: None,
        };
        writer.open();
        writer
    }

    fn active_path(&self) -> PathBuf {
        self.dir.join(ACTIVE_LOG)
    }

    fn prev_path(&self) -> PathBuf {
        self.dir.join(PREV_LOG)
    }

    fn open(&mut self) {
        if ensure_private_dir(&self.dir).is_err() {
            self.file = None;
            return;
        }
        let path = self.active_path();
        let opened = OpenOptions::new().create(true).append(true).open(&path);
        match opened {
            Ok(file) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                }
                self.size = file.metadata().map(|m| m.len()).unwrap_or(0);
                self.file = Some(file);
            }
            Err(_) => {
                self.file = None;
            }
        }
    }

    fn rotate_if_needed(&mut self, incoming: usize) {
        if self.size.saturating_add(incoming as u64) <= self.max_bytes {
            return;
        }
        self.file = None;
        let active = self.active_path();
        let prev = self.prev_path();
        let _ = fs::remove_file(&prev);
        let _ = fs::rename(&active, &prev);
        self.size = 0;
        self.open();
    }

    fn write_bytes(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.rotate_if_needed(buf.len());
        let Some(file) = self.file.as_mut() else {
            return Ok(buf.len());
        };
        let written = file.write(buf)?;
        self.size = self.size.saturating_add(written as u64);
        Ok(written)
    }

    fn flush_file(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

struct SharedFileWriter;

impl Write for SharedFileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(lock) = WRITER.get() else {
            return Ok(buf.len());
        };
        match lock.lock() {
            Ok(mut guard) => guard.write_bytes(buf),
            Err(_) => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some(lock) = WRITER.get() else {
            return Ok(());
        };
        match lock.lock() {
            Ok(mut guard) => guard.flush_file(),
            Err(_) => Ok(()),
        }
    }
}

/// Initialize global `tracing` subscriber and crash-safe panic hook.
pub fn init() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new("warn,nsh_app_rikka=info,rikka_session=info,rikka_input=info")
    });

    if let Some(dir) = log_directory() {
        let _ = LOG_DIR.set(dir.clone());
        let _ = WRITER.set(Mutex::new(BoundedLogWriter::new(dir, MAX_LOG_BYTES)));
    }

    let file_layer = fmt::layer()
        .with_ansi(false)
        .with_target(true)
        .with_writer(|| SharedFileWriter);

    let show_stderr = cfg!(debug_assertions) || std::env::var_os("RUST_LOG").is_some();
    if show_stderr {
        let stderr_layer = fmt::layer().with_target(true).with_writer(std::io::stderr);
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(file_layer)
            .with(stderr_layer)
            .try_init();
    } else {
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(file_layer)
            .try_init();
    }

    install_panic_hook();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        elevated = crate::elevated::is_elevated(),
        "Rikka desktop starting"
    );
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let line = format!(
            "PANIC version={} os={} arch={} thread={} location={}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            thread,
            location
        );
        if let Some(lock) = WRITER.get()
            && let Ok(mut guard) = lock.lock()
        {
            let _ = guard.write_bytes(line.as_bytes());
            let _ = guard.flush_file();
        }
        previous(info);
    }));
}

fn read_all_from_dir(dir: &Path) -> String {
    let mut combined = String::new();
    for name in [PREV_LOG, ACTIVE_LOG] {
        if let Ok(content) = fs::read_to_string(dir.join(name)) {
            combined.push_str(&content);
        }
    }
    combined
}

#[cfg(test)]
fn read_tail_from_dir(dir: &Path, max_bytes: usize) -> String {
    let combined = read_all_from_dir(dir);
    if combined.len() <= max_bytes {
        return combined;
    }
    let mut start = combined.len() - max_bytes;
    while !combined.is_char_boundary(start) {
        start += 1;
    }
    if let Some(nl) = combined[start..].find('\n') {
        start += nl + 1;
    }
    combined[start..].to_owned()
}

/// Return the full bounded rolling log contents (`rikka.prev.log` + `rikka.log`)
/// for diagnostics export.
pub fn full_logs() -> String {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if crate::CLIENT.get().is_some() {
        return log_directory()
            .map(|p| read_all_from_dir(&p))
            .unwrap_or_default();
    }
    let Some(dir) = LOG_DIR.get() else {
        return String::new();
    };
    if let Some(lock) = WRITER.get()
        && let Ok(mut guard) = lock.lock()
    {
        let _ = guard.flush_file();
    }
    read_all_from_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_writer_rotates_and_caps_total_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = BoundedLogWriter::new(dir.path().to_path_buf(), 128);
        for i in 0..20 {
            let line = format!("event-{i:02} payload-0123456789\n");
            writer.write_bytes(line.as_bytes()).unwrap();
        }
        writer.flush_file().unwrap();

        let active_len = fs::metadata(dir.path().join(ACTIVE_LOG)).unwrap().len();
        let prev_len = fs::metadata(dir.path().join(PREV_LOG)).unwrap().len();
        assert!(active_len <= 128);
        assert!(prev_len <= 128);

        let tail = read_tail_from_dir(dir.path(), 64);
        assert!(tail.len() <= 64);
        assert!(tail.contains("event-19"));
    }

    #[test]
    fn read_tail_handles_multibyte_utf8_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = BoundedLogWriter::new(dir.path().to_path_buf(), 1024);
        writer
            .write_bytes("第一行日志\n第二行日志\n第三行日志\n".as_bytes())
            .unwrap();
        writer.flush_file().unwrap();

        let tail = read_tail_from_dir(dir.path(), 20);
        assert!(tail.len() <= 20);
        assert!(tail.contains("第三行日志"));
    }
}
