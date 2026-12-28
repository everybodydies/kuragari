//! How the app looks: the Appearance settings.

use serde::{Deserialize, Serialize};

use crate::{Error, Inner, Kuragari, Result};

const SETTINGS_KEY: &str = "look.settings";

/// How large the covers are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum CardSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct LookSettings {
    /// Its place among the accent colours: lavender, blue, teal, green,
    /// amber, rose.
    pub accent: u8,
    pub card_size: CardSize,
    /// Pictures, names and descriptions of what wasn't started are hidden.
    pub hide_spoilers: bool,
    /// A tap on a card in Continue Watching or Next Up plays it, rather than
    /// opening its page.
    pub continue_plays: bool,
    /// A tap on an episode opens what is known of it, rather than playing it.
    pub episode_opens: bool,
}

#[uniffi::export]
impl Kuragari {
    pub fn look_settings(&self) -> LookSettings {
        self.inner.look_settings()
    }

    pub fn set_look_settings(&self, settings: LookSettings) -> Result<()> {
        self.inner.store.set(SETTINGS_KEY, &settings).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }
}

impl Inner {
    pub(crate) fn look_settings(&self) -> LookSettings {
        let saved = self.store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("reading the look: {e}");
            None
        });
        saved.unwrap_or_default()
    }
}
