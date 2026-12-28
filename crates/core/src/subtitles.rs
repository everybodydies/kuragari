//! The mpv options for how subtitles look and which ones are shown, and how
//! many channels the sound keeps.

/// Text colours, in the order Settings lists them.
pub const COLORS: &[&str] = &["#FFFFFF", "#FFE94D", "#D0D0D0", "#7FE8FF", "#9CFF8A"];
pub const BORDER_COLORS: &[&str] = &["#000000", "#404040", "#FFFFFF"];

/// How subtitles look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubtitleStyle<'a> {
    /// Empty: mpv's own.
    pub font: &'a str,
    pub size: u32,
    /// Its place in [`COLORS`].
    pub color: u8,
    pub border_size: u32,
    /// Its place in [`BORDER_COLORS`].
    pub border_color: u8,
    /// 0 none, 1 translucent box, 2 solid box.
    pub background: u8,
    /// Percent of the picture's height, from the top.
    pub position: u32,
    pub bold: bool,
    pub italic: bool,
    /// What happens to styles in the file: 0 keep, 1 scale, 2 replace with
    /// this one, 3 leave out.
    pub ass_override: u8,
}

/// "yes" or "no", as mpv writes it.
fn yes(b: bool) -> String {
    if b { "yes" } else { "no" }.into()
}

/// `lowest`: the furthest down that subtitles can sit; past 100 is below the
/// picture.
pub fn style(s: &SubtitleStyle<'_>, lowest: u32) -> Vec<(&'static str, String)> {
    let color = |list: &[&str], i: u8| list.get(usize::from(i)).unwrap_or(&list[0]).to_string();
    let font = s.font.trim();
    vec![
        ("sub-font", if font.is_empty() { "sans-serif" } else { font }.into()),
        ("sub-font-size", s.size.clamp(10, 200).to_string()),
        ("sub-color", color(COLORS, s.color)),
        ("sub-border-size", s.border_size.min(20).to_string()),
        ("sub-border-color", color(BORDER_COLORS, s.border_color)),
        ("sub-border-style", if s.background == 0 { "outline-and-shadow" } else { "background-box" }.into()),
        (
            "sub-back-color",
            match s.background {
                1 => "#99000000",
                2 => "#FF000000",
                _ => "#00000000",
            }
            .into(),
        ),
        ("sub-pos", s.position.min(lowest).to_string()),
        ("sub-bold", yes(s.bold)),
        ("sub-italic", yes(s.italic)),
        (
            "sub-ass-override",
            match s.ass_override {
                1 => "scale",
                2 => "force",
                3 => "strip",
                _ => "yes",
            }
            .into(),
        ),
    ]
}

/// Into how many channels surround sound is mixed: 0 as many as there are, 1 up
/// to 5.1, 2 stereo.
pub fn channels(choice: u8) -> &'static str {
    match choice {
        1 => "5.1,stereo",
        2 => "stereo",
        _ => "auto-safe",
    }
}

/// Which subtitles mpv picks. `langs`: the preferred ones, `mode`: 0 always,
/// 1 only when the audio is in another language, 2 off.
pub fn languages(langs: &str, mode: u8) -> [(&'static str, String); 3] {
    [
        ("slang", clean_langs(langs)),
        ("subs-with-matching-audio", yes(mode != 1)),
        ("subs-fallback", if mode == 0 { "yes" } else { "default" }.into()),
    ]
}

/// "jpn, eng ," -> "jpn,eng".
pub fn clean_langs(s: &str) -> String {
    s.split([',', ' ']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(",")
}

/// Whether subtitles of this kind, as mpv calls it, are pictures, as on a
/// Blu-ray. The players hide these during a seek. mpv draws the old picture
/// once more after it has set off; it then takes playback to be there still
/// and throws away every line up to that spot, as if they were over. Hidden
/// subtitles aren't drawn, so they don't mislead it.
pub fn are_pictures(codec: &str) -> bool {
    ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"].contains(&codec)
}
