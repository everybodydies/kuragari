//! What Kuragari notes for a problem that is reported: to a file that Settings
//! shares.

use std::backtrace::Backtrace;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use kuragari_core::dates;
use kuragari_core::log_file::{LogFile, MAX_BYTES, whole};
use log::{Level, LevelFilter, Log, Metadata, Record};

struct FileLog {
    dir: PathBuf,
    /// `None` while it can't be opened, as before an iPhone that was just
    /// started is unlocked. Each record tries again.
    file: Mutex<Option<LogFile>>,
}

static LOG: OnceLock<FileLog> = OnceLock::new();

impl Log for FileLog {
    /// Only Kuragari's own: a library may log addresses.
    fn enabled(&self, meta: &Metadata) -> bool {
        meta.level() <= Level::Info && ["kuragari", "store", "stills"].iter().any(|own| meta.target().starts_with(own))
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let words = record.args();
            self.write(&format!("[{} {} {}] {words}\n", dates::utc_stamp(), record.level(), record.target()));
        }
    }

    fn flush(&self) {}
}

impl FileLog {
    fn write(&self, line: &str) {
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if file.is_none() {
            *file = LogFile::open(&self.dir, MAX_BYTES).ok();
        }
        // Without space there is nothing else to tell it to.
        if let Some(file) = &mut *file {
            let _ = file.add(line);
        }
    }
}

/// Starts writing to files in `folder`, once. `about`: the first line, "Kuragari
/// 1.2 on iOS 26.1".
#[uniffi::export]
pub fn start_log(folder: String, about: String) {
    let mut is_first = false;
    let log = LOG.get_or_init(|| {
        is_first = true;
        FileLog { dir: folder.into(), file: Mutex::default() }
    });
    if !is_first || log::set_logger(log).is_err() {
        return;
    }
    log::set_max_level(LevelFilter::Info);
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |crash| {
        usual(crash);
        let thread = std::thread::current();
        log::error!("crash in {}: {crash}\n{}", thread.name().unwrap_or("a thread"), Backtrace::force_capture());
    }));
    log::info!("{about}");
}

/// The log to send with a problem.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SharedLog {
    /// "kuragari-log-2026-12-28.txt"
    pub name: String,
    pub text: String,
}

#[uniffi::export]
pub fn shared_log() -> SharedLog {
    let text = LOG.get().map(|log| whole(&log.dir)).unwrap_or_default();
    SharedLog { name: format!("kuragari-log-{}.txt", dates::today()), text }
}
