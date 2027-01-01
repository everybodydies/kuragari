//! What the downloads show without the server: Home, Search, and the pages of
//! what is downloaded.

use jellyfin::{Client, Item, ItemKind};
use kuragari_core::cards::{self, CardData, episode_code, join};
use kuragari_core::details::{details_text, genres_text};
use kuragari_core::downloads::{
    Account, Entry, Hit, KeptSeries, ask_for_series, find, go_on, group, group_key, in_order, next_of, now_unix, read_series, season_of,
    series_checked, series_to_ask,
};
use kuragari_core::facts::remaining_secs;
use kuragari_core::home;
use kuragari_core::people::crew;

use super::run::Desk;
use super::shelf::file_url;
use super::{saved_art, served_logo, served_poster};
use crate::about::{badges, own_facts};
use crate::people::faces;
use crate::{Card, Face, Fact, HomeRow, Kuragari};

/// A downloaded film, or the show of downloaded episodes, as its page tells of
/// it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadedTitle {
    /// The film's id, or what [`Kuragari::downloaded_show`] takes.
    pub key: String,
    pub series: bool,
    /// The season of the episode that was asked for.
    pub season: Option<i32>,
    /// The episode that was asked for, which Play starts, and whether it was
    /// watched. Without one, Play goes by the show's card.
    pub opened: Option<String>,
    pub opened_played: bool,
    pub title: String,
    pub meta: String,
    /// What `meta` ends with, which may stand on a line of its own.
    pub genres: String,
    /// Empty for a show downloaded before its details were kept, until the
    /// server is there again.
    pub overview: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub directors: String,
    pub writers: String,
    pub cast: Vec<Face>,
    pub facts: Vec<Fact>,
    /// The quality of a film's file.
    pub badges: Vec<String>,
    /// "Resume from 41:20", or "Play S1 · E5" for the episode that was asked
    /// for. A show's is on its card.
    pub play_label: String,
    /// How far a film was watched, 0 to 1.
    pub progress: f32,
    /// "24 min left", or "". For a show, the episode that Play starts.
    pub progress_label: String,
    /// Without the name of an episode that isn't started ("Hide spoilers").
    pub safe_progress_label: String,
    pub seconds_left: Option<f64>,
}

#[uniffi::export]
impl Kuragari {
    /// Whether asking the server only means waiting: it was away just now, or
    /// the iPhone has no connection.
    pub fn server_is_away(&self) -> bool {
        !self.inner.server_may_answer()
    }

    /// Whether a downloaded video starts without waiting for the server, as it
    /// didn't answer lately.
    pub fn plays_without_server(&self) -> bool {
        !self.inner.answers_soon()
    }

    /// Home's rows from what can play without the server: what to go on
    /// watching ("continue"), then the shows and the films. Empty without
    /// downloads. A show's card has what [`Kuragari::downloaded_show`] takes.
    pub fn downloaded_home(&self) -> Vec<HomeRow> {
        self.inner.downloads.get().map(Desk::home).unwrap_or_default()
    }

    /// The downloads that match `text`: shows and films, then episodes.
    pub fn search_downloads(&self, text: String) -> Vec<Card> {
        self.inner.downloads.get().map(|d| d.search(&text)).unwrap_or_default()
    }

    /// What is known of a downloaded title without the server. `id`: a film's,
    /// an episode's or a show's. `None`: nothing of it can play.
    pub fn downloaded_title(&self, id: String) -> Option<DownloadedTitle> {
        self.inner.downloads.get()?.title(&id)
    }
}

/// An episode's own picture, or a film's.
fn wide_picture(e: &Entry) -> Option<String> {
    e.still().and_then(|t| file_url(std::path::Path::new(t)))
}

impl Desk {
    /// What can play now, in the order of the Downloads screen. What another
    /// account downloaded is as if nobody had watched it, as when it plays.
    fn ready(&self) -> Vec<Entry> {
        let account = self.account();
        let mut list = self.shelf.list.with_entries(|es| in_order(es, account.as_ref())).unwrap_or_default();
        list.retain(Entry::is_here);
        list
    }

    fn home(&self) -> Vec<HomeRow> {
        let list = self.ready();
        let groups = group(&list, &Default::default(), None, |_| false);
        let mut rows = vec![HomeRow {
            key: home::CONTINUE.into(),
            title: "Continue Watching".into(),
            wide: true,
            cards: go_on(&list).into_iter().map(|e| self.wide_card(e)).collect(),
        }];
        for (series, key, title) in [(true, "downloads:shows", "Downloaded Series"), (false, "downloads:movies", "Downloaded Movies")] {
            let cards = groups.iter().filter(|g| g.series == series).map(|g| self.title_card(&g.key, &g.entries)).collect();
            rows.push(HomeRow { key: key.into(), title: title.into(), wide: false, cards });
        }
        rows.retain(|r| !r.cards.is_empty());
        rows
    }

    fn wide_card(&self, e: &Entry) -> Card {
        let item = e.item_now();
        let episode = item.kind == ItemKind::Episode;
        let left = cards::time_left(&item);
        let own = wide_picture(e);
        let (title, subtitle) = if episode {
            (item.series_name.clone().unwrap_or_else(|| item.name.clone()), join(&[episode_code(&item), left.unwrap_or_else(|| item.name.clone())]))
        } else {
            (item.name.clone(), left.unwrap_or_else(|| item.production_year.map(|y| y.to_string()).unwrap_or_default()))
        };
        let (safe_title, safe_subtitle) = cards::safe_lines(&item, &title, &subtitle);
        CardData {
            id: e.id.clone(),
            kind: cards::kind_str(item.kind),
            title,
            subtitle,
            safe_title,
            safe_subtitle,
            still: episode && own.is_some(),
            backdrop_url: if episode { saved_art(e, "backdrop.jpg").or_else(|| saved_art(e, "poster.jpg")) } else { None },
            image_url: own.or_else(|| saved_art(e, "backdrop.jpg")).or_else(|| self.poster(e)),
            logo_url: served_logo(e, self.client().as_ref()),
            progress: cards::resume_progress(&item),
            started: e.position_ticks > 0,
            played: cards::done_with(&item),
            ..Default::default()
        }
        .into()
    }

    /// A film, or a show with the episodes of it that are here.
    fn title_card(&self, key: &str, entries: &[&Entry]) -> Card {
        let first = entries[0];
        let series = first.item.kind == ItemKind::Episode;
        let title = if series { first.item.series_name.clone().unwrap_or_default() } else { first.item.name.clone() };
        let subtitle = match entries.len() {
            _ if !series => first.item.production_year.map(|y| y.to_string()).unwrap_or_default(),
            1 => "1 episode".into(),
            n => format!("{} episodes", kuragari_core::lists::about::thousands(n)),
        };
        CardData {
            id: key.into(),
            kind: if series { "series" } else { "movie" },
            safe_title: title.clone(),
            safe_subtitle: subtitle.clone(),
            title,
            subtitle,
            image_url: entries.iter().find_map(|e| self.poster(e)),
            logo_url: entries.iter().find_map(|e| served_logo(e, self.client().as_ref())),
            progress: if series || first.played { 0.0 } else { first.watched_fraction() },
            started: !series && first.is_started(),
            played: entries.iter().all(|e| e.played),
            unplayed: if series { entries.iter().filter(|e| !e.played).count() as i32 } else { 0 },
            ..Default::default()
        }
        .into()
    }

    fn poster(&self, e: &Entry) -> Option<String> {
        saved_art(e, "poster.jpg").or_else(|| served_poster(e, self.client().as_ref()))
    }

    fn search(&self, text: &str) -> Vec<Card> {
        let list = self.ready();
        let original = |series: &str| self.shelf.series(|kept| kept.get(series).and_then(|i| i.original_title.clone()));
        find(&list, text, true, true, original)
            .into_iter()
            .map(|hit| match hit {
                Hit::Title(key) => {
                    let entries: Vec<&Entry> = list.iter().filter(|e| group_key(&e.item) == key).collect();
                    self.title_card(&key, &entries)
                }
                Hit::Episode(at) => {
                    let e = &list[at];
                    let title = e.item.name.clone();
                    let subtitle = join(&[e.item.series_name.clone().unwrap_or_default(), episode_code(&e.item)]);
                    let (safe_title, safe_subtitle) = cards::safe_lines(&e.item, &title, &subtitle);
                    CardData {
                        id: e.id.clone(),
                        kind: "episode",
                        title,
                        subtitle,
                        safe_title,
                        safe_subtitle,
                        // The show's: a still could give something away.
                        image_url: self.poster(e),
                        logo_url: served_logo(e, self.client().as_ref()),
                        progress: if e.played { 0.0 } else { e.watched_fraction() },
                        started: e.is_started(),
                        played: e.played,
                        ..Default::default()
                    }
                    .into()
                }
            })
            .collect()
    }

    fn title(&self, id: &str) -> Option<DownloadedTitle> {
        let list = self.ready();
        // The server lists a title under the version watched last.
        let asked = list.iter().find(|e| e.id == id).or_else(|| list.iter().find(|e| e.has_version(id)));
        let key = asked.map_or_else(|| id.to_owned(), |e| group_key(&e.item));
        let own: Vec<Entry> = list.iter().filter(|e| group_key(&e.item) == key).cloned().collect();
        let first = own.first()?;
        let series = first.item.kind == ItemKind::Episode;
        let item = if series {
            self.shelf.series(|kept| kept.get(&key).cloned()).unwrap_or_else(|| Item {
                id: key.clone(),
                name: first.item.series_name.clone().unwrap_or_default(),
                kind: ItemKind::Series,
                ..Default::default()
            })
        } else {
            first.item_now()
        };
        let opened = asked.filter(|_| series);
        // By the marks that can be undone too, as the show's card has it: Play
        // starts what the line over it names.
        let marked = || self.episodes_to_show(&key).unwrap_or_default();
        let next = match opened {
            Some(e) => Some(e.item_now()),
            None if series => next_of(&marked()).map(Entry::item_now),
            None => None,
        };
        let text = details_text(&item, next.as_ref());
        let (directors, writers) = crew(&item);
        // With the client their photos show if the iPhone still has them. Their
        // pages need the server.
        let mut cast = self.client().map(|c| faces(&c, &item)).unwrap_or_default();
        cast.iter_mut().for_each(|face| face.id.clear());
        Some(DownloadedTitle {
            series,
            season: opened.map(|e| season_of(&e.item)),
            opened: opened.map(|e| e.id.clone()),
            opened_played: opened.is_some_and(|e| e.played),
            meta: text.meta,
            genres: genres_text(&item),
            poster_url: own.iter().find_map(|e| self.poster(e)),
            backdrop_url: own.iter().find_map(|e| saved_art(e, "backdrop.jpg")),
            directors,
            writers,
            cast,
            facts: own_facts(&item),
            badges: if series { Vec::new() } else { badges(&item) },
            play_label: text.play_label,
            progress: text.progress,
            progress_label: text.progress_label,
            safe_progress_label: text.safe_progress_label,
            seconds_left: if series { None } else { remaining_secs(&item) },
            title: item.name,
            overview: item.overview.unwrap_or_default(),
            key,
        })
    }

    // ----- The shows' details ----------------------------------------------

    /// Keeps the series of an episode that downloads, unless it is already.
    pub(super) async fn keep_series(&self, client: &Client, id: &str) {
        if !self.shelf.series(|kept| kept.contains_key(id))
            && let Err(e) = self.fetch_series(client, id).await
        {
            log::debug!("show details of {id}: {e}");
        }
    }

    /// The series `id`, if it is kept here.
    pub(crate) fn kept_series(&self, id: &str) -> Option<KeptSeries> {
        Some(KeptSeries::new(&self.shelf.store, self.shelf.series(|kept| kept.get(id).cloned())?))
    }

    async fn fetch_series(&self, client: &Client, id: &str) -> jellyfin::Result<()> {
        let item = read_series(client, id).await?;
        if item.kind == ItemKind::Series {
            self.take_series(item);
        }
        Ok(())
    }

    /// The server's newest word on a series: the kept copy follows, if any of
    /// its episodes are downloaded.
    pub(super) fn heard_of_series(&self, item: &Item) {
        let is_ours = || self.shelf.list.series_ids(None).is_some_and(|ids| ids.contains_key(&item.id));
        if self.shelf.read_only || item.kind != ItemKind::Series || !is_ours() {
            return;
        }
        // Watched state lives on the downloads themselves.
        let item = Item { user_data: None, ..item.clone() };
        self.take_series(item);
    }

    /// Keeps `item`, which the server just sent.
    fn take_series(&self, item: Item) {
        self.shelf.change_series(|kept| kept.insert(item.id.clone(), item.clone()).as_ref() != Some(&item));
        series_checked(&self.shelf.store, &item.id, now_unix());
    }

    /// Asks for the series still missing or not checked for a day, and drops those without downloads.
    pub(super) async fn tidy_series(&self, client: &Client, account: &Account) {
        if self.shelf.read_only {
            return;
        }
        // The round before may still be asking.
        let Ok(_only) = self.shelf.tidying.try_lock() else { return };
        let Some(wanted) = self.shelf.list.series_ids(Some(account)) else { return };
        self.shelf.change_series(|kept| {
            let before = kept.len();
            kept.retain(|id, _| wanted.contains_key(id));
            kept.len() != before
        });
        let due = self.shelf.series(|kept| series_to_ask(&self.shelf.store, &wanted, kept, now_unix()));
        ask_for_series(client, due, &self.shelf.refused, |item| self.take_series(item)).await;
    }
}
