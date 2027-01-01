//! What a details page says about its item.

use jellyfin::{Item, ItemKind, ticks_to_secs};

use crate::cards::*;

/// "2019–2022 · 4 seasons · TV-14 · ★ 8.4 · Drama, Mystery".
pub fn series_meta(item: &Item) -> String {
    let seasons = item
        .child_count
        .map(|n| format!("{n} season{}", if n == 1 { "" } else { "s" }))
        .unwrap_or_default();
    join(&[
        year_range(item),
        seasons,
        item.official_rating.clone().unwrap_or_default(),
        score_text(item),
        genres_text(item),
    ])
}

/// The server counts Specials as a season of a show: `item`'s count without
/// them.
pub fn count_seasons(item: &mut Item, seasons: &[Item]) {
    let regular = seasons.iter().filter(|s| s.index_number != Some(0)).count() as u32;
    item.child_count = (regular > 0).then_some(regular);
}

fn score_text(item: &Item) -> String {
    item.community_rating.map(|r| format!("★ {r:.1}")).unwrap_or_default()
}

pub fn genres_text(item: &Item) -> String {
    item.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
}

pub struct DetailsText {
    pub subtitle: String,
    pub meta: String,
    pub play_label: String,
    pub can_play: bool,
    pub can_restart: bool,
    pub progress: f32,
    pub progress_label: String,
    /// Without the name of an episode that isn't started ("Hide spoilers").
    pub safe_progress_label: String,
}

pub fn details_text(item: &Item, next_up: Option<&Item>) -> DetailsText {
    let runtime = item.runtime_secs().map(format_duration).unwrap_or_default();
    let resume = ticks_to_secs(item.resume_position_ticks());
    match item.kind {
        ItemKind::Series => {
            // The episode the play button starts, named under the buttons.
            let label = |name: fn(&Item) -> String| {
                next_up
                    .map(|ep| join(&[episode_code(ep), name(ep), time_left(ep).unwrap_or_default()]))
                    .unwrap_or_default()
            };
            let (play_label, can_play) = match next_up {
                Some(ep) if ep.resume_position_ticks() > 0 => {
                    (format!("Resume {}", episode_code(ep)), true)
                }
                Some(ep) => (format!("Play {}", episode_code(ep)), true),
                None => ("Play".to_string(), true),
            };
            DetailsText {
                subtitle: item.taglines.first().cloned().unwrap_or_default(),
                meta: series_meta(item),
                play_label,
                can_play,
                can_restart: false,
                progress: next_up.map(resume_progress).unwrap_or(0.0),
                progress_label: label(|ep| ep.name.clone()),
                safe_progress_label: label(safe_name),
            }
        }
        _ => {
            let subtitle = if item.kind == ItemKind::Episode {
                join(&[item.series_name.clone().unwrap_or_default(), episode_code(item)])
            } else {
                item.taglines.first().cloned().unwrap_or_default()
            };
            DetailsText {
                subtitle,
                meta: join(&[
                    item.production_year.map(|y| y.to_string()).unwrap_or_default(),
                    runtime,
                    item.official_rating.clone().unwrap_or_default(),
                    score_text(item),
                    genres_text(item),
                ]),
                play_label: if resume > 0.0 {
                    format!("Resume from {}", format_clock(resume))
                } else {
                    "Play".to_string()
                },
                can_play: matches!(
                    item.kind,
                    ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::MusicVideo
                ),
                can_restart: resume > 0.0,
                progress: resume_progress(item),
                progress_label: time_left(item).unwrap_or_default(),
                safe_progress_label: time_left(item).unwrap_or_default(),
            }
        }
    }
}

/// The season a series opens at by itself: its next episode's, else the first
/// one with something left to watch.
pub fn opens_at(seasons: &[Item], next_up: Option<&Item>) -> usize {
    next_up
        .and_then(|n| n.season_id.as_deref())
        .and_then(|sid| seasons.iter().position(|s| s.id == sid))
        .or_else(|| seasons.iter().position(|s| !s.played() && s.index_number != Some(0)))
        .unwrap_or(0)
}

/// Where the season an opened season or episode belongs to is in `seasons`.
pub fn season_of(opened: &Item, seasons: &[Item]) -> Option<usize> {
    if opened.kind == ItemKind::Season {
        return seasons.iter().position(|s| s.id == opened.id);
    }
    opened
        .season_id
        .as_deref()
        .and_then(|id| seasons.iter().position(|s| s.id == id))
        // Without a season id: by its number.
        .or_else(|| {
            let number = opened.parent_index_number?;
            seasons.iter().position(|s| s.index_number == Some(number))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::Client;

    #[test]
    fn finds_the_season_of_what_was_opened() {
        let item = |v: serde_json::Value| serde_json::from_value::<Item>(v).unwrap();
        let seasons = [
            item(serde_json::json!({ "Id": "s0", "Name": "Specials", "Type": "Season", "IndexNumber": 0 })),
            item(serde_json::json!({ "Id": "s1", "Name": "Season 1", "Type": "Season", "IndexNumber": 1 })),
            item(serde_json::json!({ "Id": "s2", "Name": "Season 2", "Type": "Season", "IndexNumber": 2 })),
        ];
        assert_eq!(season_of(&seasons[2], &seasons), Some(2));
        let ep = item(serde_json::json!({ "Id": "e", "Name": "E", "Type": "Episode", "SeasonId": "s1", "ParentIndexNumber": 1 }));
        assert_eq!(season_of(&ep, &seasons), Some(1));
        // No season id, or one the list doesn't have: by number.
        let ep = item(serde_json::json!({ "Id": "e", "Name": "E", "Type": "Episode", "ParentIndexNumber": 0 }));
        assert_eq!(season_of(&ep, &seasons), Some(0));
        let ep = item(serde_json::json!({ "Id": "e", "Name": "E", "Type": "Episode" }));
        assert_eq!(season_of(&ep, &seasons), None);
    }

    #[test]
    fn hide_spoilers_leaves_out_the_name_until_started() {
        let device = jellyfin::DeviceInfo {
            client: "Kuragari".into(),
            version: "0".into(),
            device: "test".into(),
            device_id: "test".into(),
        };
        let client = Client::new("http://nas:8096", device).unwrap();
        let episode = |ticks: i64, played: bool, series_art: bool| {
            let mut v = serde_json::json!({
                "Id": "e6", "Name": "Slack Tide", "Type": "Episode", "SeriesName": "Meridian",
                "ParentIndexNumber": 2, "IndexNumber": 6, "RunTimeTicks": 24_000_000_000i64,
                "ImageTags": { "Primary": "p" },
                "UserData": { "PlaybackPositionTicks": ticks, "Played": played },
            });
            if series_art {
                v["ParentThumbItemId"] = "s".into();
                v["ParentThumbImageTag"] = "t".into();
            }
            serde_json::from_value::<Item>(v).unwrap()
        };
        let fresh = episode(0, false, false);
        for card in [wide_card(&client, &fresh), poster_card(&client, &fresh)] {
            assert!(card.title == "Slack Tide" || card.subtitle.ends_with("Slack Tide"));
            assert_eq!((card.safe_title.as_str(), card.safe_subtitle.as_str()), ("Meridian", "S2 · E6"));
            assert!(card.still);
        }
        // The show's own artwork gives nothing away.
        assert!(!wide_card(&client, &episode(0, false, true)).still);

        let show: Item = serde_json::from_value(serde_json::json!({
            "Id": "s", "Name": "Meridian", "Type": "Series", "ProductionYear": 2010, "Genres": ["Drama"],
            "RunTimeTicks": 21_000_000_000_i64, "ChildCount": 3, "UserData": { "PlayedPercentage": 40.0 },
        }))
        .unwrap();
        let new = hero_from(&client, &show);
        assert_eq!((new.meta.as_str(), new.progress), ("2010 · Drama", 0.0), "nothing an episode has, nor Specials as a season");

        let hero = hero_from(&client, &fresh);
        assert_eq!((hero.meta.as_str(), hero.safe_meta.as_str()), ("S2 · E6 · Slack Tide", "S2 · E6"));
        assert!(hero.still);
        assert_eq!(hero.logo_url, None);
        // An episode has its show's.
        let mut titled = fresh.clone();
        titled.parent_logo_item_id = Some("s".into());
        titled.parent_logo_image_tag = Some("l".into());
        let logo = hero_from(&client, &titled).logo_url;
        assert!(logo.as_deref().unwrap().contains("/Items/s/Images/Logo?"));
        // Its page opens with it, from any card.
        for card in [wide_card(&client, &titled), poster_card(&client, &titled)] {
            assert_eq!(card.logo_url, logo);
        }
        let label = |ep: &Item| {
            let series = Item { kind: ItemKind::Series, ..Item::default() };
            details_text(&series, Some(ep)).safe_progress_label
        };
        assert_eq!(label(&fresh), "S2 · E6");

        // Started or watched: named again.
        let started = episode(12_000_000_000, false, false);
        assert_eq!(hero_from(&client, &started).safe_meta, "S2 · E6 · Slack Tide · 20 min left");
        assert!(!hero_from(&client, &started).still);
        assert_eq!(label(&episode(0, true, false)), "S2 · E6 · Slack Tide");

        // Watched again: what is left of it, without the mark.
        let again = episode(12_000_000_000, true, false);
        let card = wide_card(&client, &again);
        assert!(!card.played && card.progress == 0.5 && card.subtitle.ends_with("20 min left"));
        assert_eq!(hero_from(&client, &again).progress, 0.5);
        assert_eq!(details_text(&again, None).progress, 0.5);
        assert!(wide_card(&client, &episode(0, true, false)).played);
        assert_eq!(episode_name(Some(3)), "Episode 3");
        assert_eq!(episode_name(None), "Episode");
    }
    #[test]
    fn specials_are_no_season_of_the_count() {
        let season = |n| Item { index_number: Some(n), ..Item::default() };
        let mut show = Item { child_count: Some(3), ..Item::default() };
        count_seasons(&mut show, &[season(0), season(1), season(2)]);
        assert_eq!(series_meta(&show), "2 seasons");
        count_seasons(&mut show, &[season(0)]);
        assert_eq!(show.child_count, None);
    }
}
