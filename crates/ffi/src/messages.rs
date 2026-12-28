//! The short messages in the app that the user can turn off.

use kuragari_core::messages::{About, MessageGroup as Group};
use serde::{Deserialize, Serialize};

use crate::{Error, Inner, Kuragari, Result};

const SETTINGS_KEY: &str = "messages.settings";

/// What a message is about, see [`Group`]. The app leaves those out whose
/// switch is off, unless they are errors or have a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum MessageGroup {
    Sync,
    Lists,
    Requests,
    Downloads,
}

/// See [`About`]: what a message is about, so that the next one about the same
/// takes its place.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageAbout {
    pub what: String,
    pub items: Vec<String>,
    pub several: String,
}

impl From<About> for MessageAbout {
    fn from(a: About) -> Self {
        MessageAbout { what: a.what, items: a.items, several: a.several }
    }
}

impl From<MessageAbout> for About {
    fn from(a: MessageAbout) -> Self {
        About { what: a.what, items: a.items, several: a.several }
    }
}

/// `new` takes the place of `before`, a message about the same.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct JoinedMessage {
    pub about: MessageAbout,
    /// What to say now, `None` if that stays as it is.
    pub message: Option<String>,
}

#[uniffi::export]
pub fn join_messages(before: MessageAbout, new: MessageAbout) -> JoinedMessage {
    let mut about = About::from(new);
    let message = about.take_in(&before.into());
    JoinedMessage { about: about.into(), message }
}

impl From<Group> for MessageGroup {
    fn from(group: Group) -> Self {
        match group {
            Group::Sync => Self::Sync,
            Group::Lists => Self::Lists,
            Group::Requests => Self::Requests,
            Group::Downloads => Self::Downloads,
        }
    }
}

/// Something to say, for a call that answers with it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Said {
    pub message: String,
    pub group: Option<MessageGroup>,
}

/// Which messages show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct MessageSettings {
    pub sync: bool,
    pub lists: bool,
    pub requests: bool,
    pub downloads: bool,
}

impl Default for MessageSettings {
    fn default() -> Self {
        Self { sync: true, lists: true, requests: true, downloads: true }
    }
}

impl MessageSettings {
    pub(crate) fn shows(&self, group: MessageGroup) -> bool {
        match group {
            MessageGroup::Sync => self.sync,
            MessageGroup::Lists => self.lists,
            MessageGroup::Requests => self.requests,
            MessageGroup::Downloads => self.downloads,
        }
    }
}

#[uniffi::export]
impl Kuragari {
    pub fn message_settings(&self) -> MessageSettings {
        self.inner.message_settings()
    }

    pub fn set_message_settings(&self, settings: MessageSettings) -> Result<()> {
        self.inner.store.set(SETTINGS_KEY, &settings).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }
}

impl Inner {
    pub(crate) fn message_settings(&self) -> MessageSettings {
        let saved = self.store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("reading which messages to show: {e}");
            None
        });
        saved.unwrap_or_default()
    }
}
