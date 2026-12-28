//! The log file: what is logged also goes to `kuragari.log`, with crashes,
//! so there is something to send when a problem is reported.

use std::backtrace::Backtrace;
use std::io::{self, Write};
use std::path::PathBuf;

use kuragari_core::log_file::{LogFile, MAX_BYTES, without_secrets};

use crate::app::Paths;

/// The folder with the log files, for Settings to open.
pub fn dir(paths: &Paths) -> PathBuf {
    paths.data_dir.join("logs")
}

/// Starts logging, to the terminal and the file. RUST_LOG says what is logged;
/// without it that is up to [`set_detailed`].
pub fn start(paths: &Paths) {
    let dir = dir(paths);
    let file = LogFile::open(&dir, MAX_BYTES)
        .inspect_err(|e| eprintln!("[kuragari] no log file in {}: {e}", dir.display()))
        .ok();
    let env = env_logger::Env::default().default_filter_or("store=debug,kuragari=debug");
    env_logger::Builder::from_env(env)
        .target(env_logger::Target::Pipe(Box::new(Both { file })))
        .init();
    set_detailed(false);

    // In place of the usual message, which would go to the terminal with any
    // token that is in it.
    std::panic::set_hook(Box::new(|crash| {
        let thread = std::thread::current();
        // Always, as nobody runs a crash a second time with RUST_BACKTRACE.
        log::error!("crash in {}: {crash}\n{}", thread.name().unwrap_or("a thread"), Backtrace::force_capture());
    }));
    log::info!("Kuragari {} on {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
}

/// "Debug logging" in Settings.
pub fn set_detailed(on: bool) {
    if std::env::var_os("RUST_LOG").is_none() {
        log::set_max_level(if on { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    }
}

/// The terminal and the file. env_logger writes one record at a time.
struct Both {
    file: Option<LogFile>,
}

impl Write for Both {
    fn write(&mut self, record: &[u8]) -> io::Result<usize> {
        // The system may keep what goes to the terminal, in its own log.
        let safe = without_secrets(&String::from_utf8_lossy(record));
        // There may be no terminal, or no space for the file: neither must
        // keep the other from being written.
        let _ = io::stderr().write_all(safe.as_bytes());
        if let Some(file) = &mut self.file {
            let _ = file.add(&safe);
        }
        Ok(record.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
