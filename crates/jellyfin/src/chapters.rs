//! Finding the intro, credits, recap and preview by a video's chapter names,
//! for what the server has no markers for.

use crate::models::{Chapter, MediaSegment, SegmentKind};

/// A chapter shorter than this is not worth skipping.
const SHORTEST: f64 = 3.0;
/// Longer, and the name means something else: "Opening" can be the first act
/// of a film. Long openings run to two and a half minutes.
const LONGEST_INTRO: f64 = 180.0;
const LONGEST_PREVIEW: f64 = 180.0;
/// Recaps at the start of a season go on for longer.
const LONGEST_RECAP: f64 = 300.0;
/// An "Ending" longer than this is the story's. "Credits" can be any length.
const LONGEST_ENDING: f64 = 300.0;
/// "Credits" and "Ending" before this share of the video aren't those at its
/// end.
const CREDITS_EARLIEST: f64 = 0.5;

/// The markers for playback: what the server marked, and from the chapter
/// names the kinds it didn't. Sorted by start.
pub fn fill_segments(marked: &[MediaSegment], chapters: &[Chapter], duration: f64) -> Vec<MediaSegment> {
    let mut out = marked.to_vec();
    out.extend(chapter_segments(chapters, duration).into_iter().filter(|c| marked.iter().all(|m| m.kind != c.kind)));
    out.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));
    out
}

/// The parts `chapters` name, in a video of `duration` seconds.
pub fn chapter_segments(chapters: &[Chapter], duration: f64) -> Vec<MediaSegment> {
    if !(duration > 0.0) {
        return Vec::new();
    }
    let mut starts: Vec<(f64, Option<Named>)> = chapters.iter().map(|c| (c.start_secs(), named(&c.name))).collect();
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    // With an "Opening" as well, "Intro" is the scene before it.
    // In the same way "Ending" beside "Credits" is how the story ends.
    let has = |name| starts.iter().any(|(_, n)| *n == Some(name));
    let (has_opening, has_credits) = (has(Named::Opening), has(Named::Credits));
    starts
        .iter()
        .enumerate()
        .filter_map(|(i, &(start, name))| {
            let name = name?;
            if (has_opening && name == Named::Intro) || (has_credits && name == Named::Ending) {
                return None;
            }
            let next = starts[i + 1..].iter().map(|(t, _)| *t).find(|t| *t > start);
            let end = next.unwrap_or(duration).min(duration);
            let length = end - start;
            let fits = length >= SHORTEST
                && length <= name.longest()
                && (name.kind() != SegmentKind::Outro || start >= duration * CREDITS_EARLIEST);
            fits.then_some(MediaSegment { kind: name.kind(), start_secs: start, end_secs: end })
        })
        .collect()
}

/// What a chapter name says the chapter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Opening,
    /// The opening, or in some anime the scene before it.
    Intro,
    /// The credits, or in some films how the story ends.
    Ending,
    Credits,
    Recap,
    Preview,
}

impl Named {
    fn kind(self) -> SegmentKind {
        match self {
            Named::Opening | Named::Intro => SegmentKind::Intro,
            Named::Ending | Named::Credits => SegmentKind::Outro,
            Named::Recap => SegmentKind::Recap,
            Named::Preview => SegmentKind::Preview,
        }
    }

    fn longest(self) -> f64 {
        match self {
            Named::Opening | Named::Intro => LONGEST_INTRO,
            Named::Ending => LONGEST_ENDING,
            Named::Credits => f64::INFINITY,
            Named::Recap => LONGEST_RECAP,
            Named::Preview => LONGEST_PREVIEW,
        }
    }
}

/// The whole name has to match, so "Operation" is no opening. Capitals,
/// punctuation around it and a number at the end ("OP2", "Ending 1") don't
/// matter.
fn named(name: &str) -> Option<Named> {
    let name = name.to_lowercase();
    let name = name.trim_matches(|c: char| !c.is_alphanumeric());
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || !c.is_alphanumeric());
    let words = name.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(match words.as_str() {
        "op" | "opening" | "opening credits" | "opening song" | "opening theme" | "opening titles"
        | "main titles" | "title sequence" | "theme song" => Named::Opening,
        "intro" | "introduction" => Named::Intro,
        "ed" | "ending" | "ending song" | "ending theme" | "closing" | "closing theme" | "outro" => Named::Ending,
        "credits" | "end credits" | "ending credits" | "closing credits" | "credit roll" => Named::Credits,
        "recap" | "previously" | "previously on" => Named::Recap,
        "preview" | "next episode" | "next episode preview" | "next time" => Named::Preview,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters(list: &[(f64, &str)]) -> Vec<Chapter> {
        list.iter().map(|(at, name)| Chapter::new(*at, name)).collect()
    }

    fn found(list: &[(f64, &str)], duration: f64) -> Vec<(SegmentKind, f64, f64)> {
        chapter_segments(&chapters(list), duration).iter().map(|s| (s.kind, s.start_secs, s.end_secs)).collect()
    }

    #[test]
    fn an_anime_episode() {
        // "Intro" is the scene before the opening here.
        let list = [(0.0, "Intro"), (95.0, "Opening"), (185.0, "Part A"), (700.0, "Part B"), (1310.0, "Ending"), (1400.0, "Preview")];
        assert_eq!(
            found(&list, 1420.0),
            [
                (SegmentKind::Intro, 95.0, 185.0),
                (SegmentKind::Outro, 1310.0, 1400.0),
                (SegmentKind::Preview, 1400.0, 1420.0),
            ]
        );
        // Without one it is the opening. The order doesn't matter.
        assert_eq!(found(&[(90.0, "Episode"), (0.0, "Intro")], 1420.0), [(SegmentKind::Intro, 0.0, 90.0)]);
    }

    #[test]
    fn the_whole_name_has_to_match() {
        for (name, kind) in [
            ("OP", SegmentKind::Intro),
            ("op2", SegmentKind::Intro),
            ("  Opening 1 ", SegmentKind::Intro),
            ("[Opening  Credits]", SegmentKind::Intro),
            ("ED", SegmentKind::Outro),
            ("ENDING", SegmentKind::Outro),
            ("End Credits", SegmentKind::Outro),
            ("Previously on...", SegmentKind::Recap),
            ("Next Episode", SegmentKind::Preview),
        ] {
            assert_eq!(named(name).map(Named::kind), Some(kind), "{name}");
        }
        for name in ["", "3", "Operation", "Editor", "Opening the door", "Happy ending", "Chapter 1", "Part A", "オープ", "İ"] {
            assert_eq!(named(name), None, "{name}");
        }
    }

    #[test]
    fn chapters_of_the_wrong_length_or_place_are_left_alone() {
        // The first act of a film, and how its story ends.
        assert!(found(&[(0.0, "Opening"), (600.0, "2"), (5000.0, "Ending"), (6000.0, "4")], 7000.0).is_empty());
        // A film's credits can be long.
        assert_eq!(found(&[(6000.0, "Credits")], 7000.0), [(SegmentKind::Outro, 6000.0, 7000.0)]);
        // With those, "Ending" is the last scene.
        assert_eq!(found(&[(6300.0, "Ending"), (6550.0, "End Credits")], 7000.0), [(SegmentKind::Outro, 6550.0, 7000.0)]);
        // "Credits" over the first scene.
        assert!(found(&[(60.0, "Credits"), (150.0, "2")], 7000.0).is_empty());
        // Too short, two at one time, and past the end.
        assert!(found(&[(0.0, "Intro"), (1.0, "2")], 100.0).is_empty());
        assert_eq!(found(&[(0.0, "OP"), (0.0, "x"), (30.0, "2")], 100.0), [(SegmentKind::Intro, 0.0, 30.0)]);
        assert!(found(&[(120.0, "ED")], 100.0).is_empty());
        // No length known yet.
        assert!(found(&[(0.0, "OP"), (30.0, "2")], 0.0).is_empty());
        assert!(found(&[(0.0, "OP"), (30.0, "2")], f64::NAN).is_empty());
    }

    #[test]
    fn the_servers_markers_come_first() {
        let marked = [MediaSegment { kind: SegmentKind::Intro, start_secs: 10.0, end_secs: 80.0 }];
        let list = chapters(&[(0.0, "Recap"), (12.0, "Opening"), (100.0, "A"), (1300.0, "Ending")]);
        let all = fill_segments(&marked, &list, 1400.0);
        assert_eq!(all.iter().map(|s| (s.kind, s.start_secs)).collect::<Vec<_>>(), [
            (SegmentKind::Recap, 0.0),
            (SegmentKind::Intro, 10.0),
            (SegmentKind::Outro, 1300.0),
        ]);
        assert_eq!(fill_segments(&marked, &[], 1400.0), marked);
    }
}
