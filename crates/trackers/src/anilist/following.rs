//! Where the people the viewer follows stand with one anime.
//!
//! Docs: "Page.mediaList" with `isFollowing`
//! (<https://docs.anilist.co/reference/object/page>).

use serde::Deserialize;
use serde_json::{Value, json};

use super::saved::Kind;
use super::{Client, ListStatus, PAGE_MAX, mal_only, score_100};
use crate::Result;

/// Someone the viewer follows, with their entry for the anime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Following {
    pub name: String,
    pub avatar: Option<String>,
    /// Their profile on anilist.co.
    pub url: Option<String>,
    pub status: ListStatus,
    pub progress: u32,
    /// 1 to 100, whatever scale they rate on; `None` when not rated.
    pub score: Option<u32>,
}

/// What [`Client::following`] finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FollowingPage {
    /// Whose entry changed last comes first.
    pub people: Vec<Following>,
    /// There may be more than AniList gives at once.
    pub more: bool,
    /// Total episodes of the anime; `None` while unknown, or without people.
    pub episodes: Option<u32>,
}

fn following_query() -> String {
    format!(
        "query ($id: Int) {{ \
Page(page: 1, perPage: {PAGE_MAX}) {{ mediaList(mediaId: $id, type: ANIME, isFollowing: true, sort: [UPDATED_TIME_DESC]) {{ \
status progress score(format: POINT_100) media {{ episodes }} user {{ id name siteUrl avatar {{ large }} }} }} }} }}"
    )
}

#[derive(Deserialize)]
struct Avatar {
    large: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: u64,
    name: String,
    site_url: Option<String>,
    avatar: Option<Avatar>,
}

#[derive(Deserialize)]
struct Row {
    status: ListStatus,
    progress: Option<u32>,
    #[serde(default, deserialize_with = "score_100")]
    score: Option<u32>,
    user: User,
}

impl Client {
    /// The entries for `media_id` of the people the viewer follows, without
    /// the viewer's own. One lookup.
    pub async fn following(&self, media_id: u64) -> Result<FollowingPage> {
        // Only an AniList account follows anyone there.
        if self.is_mal() || mal_only(media_id).is_some() {
            return Ok(FollowingPage::default());
        }
        let viewer = self.viewer().await?.id;
        let d = self.ask(Kind::Friends, &format!("friends:{media_id}"), &following_query(), json!({ "id": media_id })).await?;
        let rows = d.pointer("/Page/mediaList").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        // One that can't be read (a deleted user, a new status) is left out.
        let people = rows.iter().filter_map(|v| Row::deserialize(v).ok()).filter(|r| r.user.id != viewer);
        Ok(FollowingPage {
            people: people
                .map(|r| Following {
                    name: r.user.name,
                    avatar: r.user.avatar.and_then(|a| a.large),
                    url: r.user.site_url,
                    status: r.status,
                    progress: r.progress.unwrap_or(0),
                    score: r.score,
                })
                .collect(),
            more: rows.len() >= PAGE_MAX,
            // Every row has the same anime.
            episodes: rows.iter().find_map(|r| r.pointer("/media/episodes")?.as_u64()).and_then(|n| u32::try_from(n).ok()),
        })
    }
}
