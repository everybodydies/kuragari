//! Skipping intros, credits and other marked parts: what the settings and a
//! show's own choices say.

use jellyfin::SegmentKind;
use serde::{Deserialize, Serialize};
use store::Store;

/// What happens at each kind of part: 0 nothing, 1 a button, 2 it is skipped
/// by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skips {
    pub intro: u8,
    pub recap: u8,
    pub credits: u8,
    pub preview: u8,
}

impl Skips {
    pub fn mode(self, kind: SegmentKind) -> u8 {
        match kind {
            SegmentKind::Intro => self.intro,
            SegmentKind::Recap => self.recap,
            SegmentKind::Outro => self.credits,
            SegmentKind::Preview => self.preview,
            _ => 0,
        }
    }
}

/// A show's own [`ShowSkips`], by series id.
const SHOW_SKIPS_KEY_PREFIX: &str = "show-skips.";
/// From when a show could only have its intro never skipped. Read until the
/// show's choices are saved again.
const KEEP_INTRO_KEY_PREFIX: &str = "keep-intro.";

/// A show's own say over the "Skip ..." settings, with their values. `None`:
/// as in Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShowSkips {
    pub intro: Option<u8>,
    pub recap: Option<u8>,
    pub credits: Option<u8>,
    pub preview: Option<u8>,
}

impl ShowSkips {
    /// One choice from the show's page. `part`: 0 intros, 1 recaps,
    /// 2 credits, 3 previews, -1 all of them. `mode` -1: as in Settings.
    pub fn choose(&mut self, part: i32, mode: i32) {
        let mode = u8::try_from(mode).ok().filter(|m| *m <= 2);
        match part {
            0 => self.intro = mode,
            1 => self.recap = mode,
            2 => self.credits = mode,
            3 => self.preview = mode,
            _ => *self = ShowSkips { intro: mode, recap: mode, credits: mode, preview: mode },
        }
    }

    /// The show's own choice for `kind`; -1: as in Settings.
    pub fn own_mode(self, kind: SegmentKind) -> i32 {
        let own = match kind {
            SegmentKind::Recap => self.recap,
            SegmentKind::Outro => self.credits,
            SegmentKind::Preview => self.preview,
            _ => self.intro,
        };
        own.map_or(-1, i32::from)
    }

    /// The settings as they apply to this show.
    pub fn over(self, all: Skips) -> Skips {
        Skips {
            intro: self.intro.unwrap_or(all.intro),
            recap: self.recap.unwrap_or(all.recap),
            credits: self.credits.unwrap_or(all.credits),
            preview: self.preview.unwrap_or(all.preview),
        }
    }
}

/// What this series has of its own.
pub fn show_skips(store: &Store, series_id: &str) -> ShowSkips {
    let saved = store.get::<ShowSkips>(&format!("{SHOW_SKIPS_KEY_PREFIX}{series_id}")).and_then(|own| match own {
        Some(own) => Ok(own),
        None => {
            let keep = store.get::<bool>(&format!("{KEEP_INTRO_KEY_PREFIX}{series_id}"))?.unwrap_or(false);
            Ok(ShowSkips { intro: keep.then_some(0), ..ShowSkips::default() })
        }
    });
    saved.unwrap_or_else(|e| {
        log::warn!("couldn't read the skip choices of {series_id}: {e}");
        ShowSkips::default()
    })
}

pub fn save_show_skips(store: &Store, series_id: &str, skips: ShowSkips) -> store::Result<()> {
    let key = format!("{SHOW_SKIPS_KEY_PREFIX}{series_id}");
    if skips == ShowSkips::default() {
        store.delete(&key)?;
    } else {
        store.set(&key, &skips)?;
    }
    store.delete(&format!("{KEEP_INTRO_KEY_PREFIX}{series_id}"))?;
    Ok(())
}
