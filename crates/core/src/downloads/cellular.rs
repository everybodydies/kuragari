//! "Don't download over cellular": what a check of the connection means for
//! the queue.

/// What the last check of the connection said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Connection {
    #[default]
    NotChecked,
    NotCellular,
    Cellular,
    /// The system doesn't say; downloads run.
    Unknown,
    /// No connection that reaches the server: starting anything now would only fail.
    None,
}

impl Connection {
    /// Downloads wait for another connection: the setting is on (`avoid`) and
    /// this is cellular.
    pub fn holds(self, avoid: bool) -> bool {
        avoid && self == Connection::Cellular
    }

    /// Whether downloads may start: with the setting on (`avoid`), not on
    /// cellular, without a connection, nor before the first check.
    pub fn may_start(self, avoid: bool) -> bool {
        !avoid || matches!(self, Connection::NotCellular | Connection::Unknown)
    }
}

/// Checks without an answer in a row before a known one is given up, so a
/// hiccup on cellular doesn't start downloads.
const CELLULAR_MISSES: u32 = 3;

/// What `answer` makes of the connection; `misses` counts checks without one.
pub fn connection_after(before: Connection, answer: Option<netcost::Link>, misses: &mut u32) -> Connection {
    if let Some(link) = answer {
        *misses = 0;
        return match link {
            netcost::Link::Cellular => Connection::Cellular,
            netcost::Link::Other => Connection::NotCellular,
            netcost::Link::Offline => Connection::None,
        };
    }
    *misses += 1;
    if before == Connection::NotChecked || *misses >= CELLULAR_MISSES { Connection::Unknown } else { before }
}

/// In a toast in place of "Downloading".
pub const HELD_TOAST: &str = "Waiting for Wi-Fi to download";
