//! The iPhone's shared parts, and the animations, colours, corners and text sizes it writes
//! out itself instead of taking them from its `Theme`. The desktop's own values are checked
//! by `src/own_values.rs`. Spacing isn't checked here: `Theme` has names for very little of it.

use regex::Regex;

use crate::source::{File, IPHONE, Lang, none};

/// What only the shared part writes, where that is, and what to use elsewhere.
const PARTS: &[(&str, &str, &str)] = &[
    (
        r"\.contextMenu\b|\bcontextMenu \{",
        "ios/Kuragari/Shared/HoldMenu.swift",
        "holdMenu, or its symbols take the accent",
    ),
    (
        r"\bColor\.(red|green|yellow)\b|[(:?] ?\.(red|green|yellow)\b",
        "ios/Kuragari/Shared/Theme.swift",
        "Theme.danger, Theme.success or Theme.warning",
    ),
];

fn own(files: &[File]) -> Vec<String> {
    let mut found = Vec::new();
    for (pattern, home, instead) in PARTS {
        let pattern = Regex::new(pattern).unwrap();
        for file in files.iter().filter(|f| f.path != *home) {
            found.extend(
                pattern
                    .find_iter(&file.code)
                    .map(|m| format!("{}: use {instead}", file.place(m.start()))),
            );
        }
    }
    found
}

#[test]
fn the_iphone_uses_its_shared_parts() {
    none(
        own(&IPHONE),
        "A copy of what ios/Kuragari/Shared already has.",
    );
}

#[test]
fn finds_a_menu_and_a_colour_of_its_own() {
    let count = |src: &str| own(&[File::new("x", src, Lang::Swift)]).len();
    assert_eq!(count("x.contextMenu { a }"), 1);
    assert_eq!(
        count("x.holdMenu { a }.contentShape(.contextMenuPreview, b)"),
        0
    );
    assert_eq!(count(".tint(.red)"), 1);
    assert_eq!(count("on ? .green : .primary"), 1);
    assert_eq!(count(".tint(Theme.danger)"), 0);
}

/// Where the iPhone's shared values have their names.
const NAMED: &[&str] = &[
    "ios/Kuragari/Shared/Theme.swift",
    "ios/Kuragari/Player/PlayerGlass.swift",
];

/// What a view writes out itself, and what to use instead.
const VALUES: &[(&str, &str)] = &[
    (
        r"\.(easeIn|easeOut|easeInOut|linear|spring|interactiveSpring|interpolatingSpring|smooth|snappy|bouncy|timingCurve)\b(\([^()]*\))?|\bwithAnimation\s*(\(\s*\)\s*)?\{|\bwithDuration: *[\d.]+",
        "Theme.appear, Theme.move or another animation with a name (docs/design/motion.md)",
    ),
    (
        r"\b(UI)?Color\((white|red|hue|hex): *[^,()]*|\bColor\(uiColor: *\.\w+\)|(\bColor|[(:?,] ?)\.(blue|orange|purple|pink|indigo|teal|cyan|mint|brown|gray)\b",
        "a colour of Theme",
    ),
    (
        r"\bcornerRadius: *\d[\d.]*",
        "Theme.radius or Theme.artRadius",
    ),
    (
        r"\.system\(size: *[^,)]*",
        "a text style such as .headline, which follows the text size set in iOS",
    ),
];

/// Values that are meant to be a view's own. (file, value, why)
const OWN: &[(&str, &str, &str)] = &[
    (
        "Shared/SheetBar.swift",
        "cornerRadius: 24",
        "the corners of the button in iOS's own question, which this one looks like",
    ),
    (
        "Downloads/DownloadsView.swift",
        ".easeOut(duration: 0.12)",
        "the words of what was picked are gone before the page's name comes back",
    ),
    (
        "Browse/DetailsView.swift",
        ".easeOut(duration: 0.12)",
        "the old one is gone before the new one can be read through it",
    ),
    (
        "Shared/TitlePage.swift",
        ".easeOut(duration: 0.12)",
        "what the banner doesn't cover is gone before the page has landed in it",
    ),
    (
        "Browse/LibraryParts.swift",
        ".easeOut(duration: 0.16)",
        "comes only once the old one is gone",
    ),
    (
        "Browse/LibraryParts.swift",
        ".easeOut(duration: 0.1)",
        "the old one is gone before the new one can be read through it",
    ),
    (
        "Browse/MainAction.swift",
        ".easeOut(duration: 0.1)",
        "the old one is gone before the new one can be read through it",
    ),
    (
        "Browse/TitleFacts.swift",
        ".easeOut(duration: 0.1)",
        "the old one is gone before the new one can be read through it",
    ),
    (
        "Player/PlayerView.swift",
        ".easeOut(duration: 0.12)",
        "the old one is gone before the new one can be read through it",
    ),
    (
        "Downloads/DownloadParts.swift",
        ".linear(duration: 0.5)",
        "a download goes on evenly",
    ),
    (
        "Downloads/DownloadsView.swift",
        ".linear(duration: 0.5)",
        "a download goes on evenly",
    ),
    (
        "Shared/Artwork.swift",
        ".easeOut(duration: 0.24)",
        "a picture that loads late fades in",
    ),
    (
        "Shared/Cards.swift",
        ".easeInOut(duration: 0.9)",
        "placeholders breathe",
    ),
    (
        "Shared/PosterPlaces.swift",
        ".easeOut(duration: 0.18)",
        "posters come in one after another",
    ),
    (
        "Shared/PosterPlaces.swift",
        ".smooth(duration: 0.55)",
        "posters come in one after another",
    ),
    (
        "Browse/Episodes.swift",
        ".blue",
        "the swipe to download, which Theme has no colour for",
    ),
    (
        "Browse/ServerDelete.swift",
        ".systemGray3",
        "looks like iOS's own bubble",
    ),
    (
        "Settings/LanguageSettingsView.swift",
        "Color(white:",
        "stands in for a video behind the subtitles",
    ),
    (
        "Settings/LanguageSettingsView.swift",
        "Color(red:",
        "the colour picked for the subtitles",
    ),
    (
        "Downloads/FinishedCard.swift",
        "cornerRadius: 4",
        "a very small poster",
    ),
    (
        "Tracking/FixMatchSheet.swift",
        "cornerRadius: 4",
        "a very small poster",
    ),
    (
        "Downloads/FinishedCard.swift",
        "cornerRadius: 28",
        "a card of glass",
    ),
    (
        "Shared/Toast.swift",
        "cornerRadius: 22",
        "a message, as round as a pill on one line",
    ),
    (
        "Shared/Toast.swift",
        ".timingCurve(1 / 3, start / 3",
        "a swiped message flies out as fast as the finger was, so the curve is another each time",
    ),
    (
        "Shared/AwayNotice.swift",
        "cornerRadius: 22",
        "half its sign, which is round, and the same as a message's",
    ),
    (
        "Shared/AwayNotice.swift",
        ".system(size: 17",
        "the sign is as big with every text size, or it would outgrow its circle",
    ),
    (
        "Browse/LetterStrip.swift",
        ".system(size: 11",
        "all letters have to fit beside the posters",
    ),
    (
        "Browse/PersonView.swift",
        ".system(size: max(side",
        "initials, as a share of the photo they stand in for",
    ),
    (
        "Downloads/DownloadParts.swift",
        ".system(size: inside",
        "a symbol inside a ring",
    ),
    (
        "Player/PlayerControls.swift",
        ".system(size:",
        "symbols in the player's buttons, whose size is fixed",
    ),
    (
        "Player/VolumeSlider.swift",
        ".system(size: 16",
        "a symbol in the player",
    ),
    (
        "Settings/LanguageSettingsView.swift",
        ".system(size: size",
        "the size picked for the subtitles",
    ),
    (
        "Shared/Cards.swift",
        ".system(size: 34",
        "the play sign on a picture",
    ),
];

/// Each value a view writes out itself: its file, place, the value and what to use.
fn values(files: &[File]) -> Vec<(&str, String, &str, &'static str)> {
    let mut found = Vec::new();
    for (pattern, instead) in VALUES {
        let pattern = Regex::new(pattern).unwrap();
        for file in files.iter().filter(|f| !NAMED.contains(&f.path.as_str())) {
            found.extend(pattern.find_iter(&file.code).map(|m| {
                (
                    file.path.as_str(),
                    file.place(m.start()),
                    m.as_str(),
                    *instead,
                )
            }));
        }
    }
    found
}

#[test]
fn the_iphone_takes_its_look_from_the_theme() {
    for path in NAMED {
        crate::source::file(&IPHONE, path);
    }
    let found = values(&IPHONE);
    let may = |path: &str, value: &str| {
        OWN.iter()
            .position(|(f, v, _)| path.ends_with(f) && value.contains(v))
    };
    for (i, one) in OWN.iter().enumerate() {
        assert!(
            found.iter().any(|(f, _, v, _)| may(f, v) == Some(i)),
            "nothing uses {one:?} any more: take it out of OWN in crates/alike/src/parts.rs"
        );
    }
    none(
        found
            .iter()
            .filter(|(f, _, v, _)| may(f, v).is_none())
            .map(|(_, place, value, instead)| format!("{place} {value}: use {instead}"))
            .collect(),
        "A view with an animation, colour, corner or text size of its own. If it has to be, put\nit into OWN in crates/alike/src/parts.rs and say why.",
    );
}

#[test]
fn finds_a_value_of_its_own() {
    let count = |src: &str| values(&[File::new("x", src, Lang::Swift)]).len();
    for src in [
        "withAnimation(.easeOut(duration: 0.3)) { a }",
        "withAnimation(.snappy) { a }",
        "withAnimation { a }",
        "x.animation(.spring(response: 0.3), value: b)",
        "UIView.animate(withDuration: 0.3) { a }",
        ".fill(Color(white: 0.2))",
        ".tint(.blue)",
        "Color.orange",
        ".clipShape(.rect(cornerRadius: 9))",
        ".font(.system(size: 15))",
    ] {
        assert_eq!(count(src), 1, "{src}");
    }
    for src in [
        "withAnimation(Theme.move) { a }",
        ".transition(.opacity.animation(Theme.appear.delay(0.1)))",
        "NotificationCenter.default",
        ".foregroundStyle(.white)",
        "Color.black.opacity(0.4)",
        ".clipShape(.rect(cornerRadius: Theme.radius))",
        ".font(.headline)",
        "// .easeOut(duration: 0.3)",
    ] {
        assert_eq!(count(src), 0, "{src}");
    }
}
