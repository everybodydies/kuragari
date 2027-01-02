//! Filter-and-sort menus: one model behind the `FilterMenu` component
//! (ui/filter-menu.slint), used by Library, Search, Downloads and others.
//!
//! A [`Menu`] is a list of groups. A sort group picks one order and a
//! direction; a single-choice group picks one choice (the first is the
//! "everything" default, such as "All"); a multi-choice group picks any
//! number, and none picked means no filter. Screens build their menu, call
//! [`Menu::to_ui`] / [`Menu::update_ui`] to show it, forward the
//! component's callbacks to [`Menu::toggle`], [`Menu::set_direction`] and
//! [`Menu::reset`], and read the picks back by key.
//!
//! Picks are saved by choice key, not position, so a menu whose choices
//! change between visits (a library's genres) keeps what still exists.

use kuragari_core::lists::catalogue::{ANIME_FORMATS, ANIME_GENRES, SIMKL_FORMATS, SIMKL_GENRES, genre_label};
#[cfg_attr(not(test), allow(unused_imports))] // the preview has no title pages of its own
pub use kuragari_core::lists::catalogue::simkl_genre;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use slint::{Model, ModelExt, ModelRc, SharedString, VecModel};

use crate::{FilterChoice, FilterGroup, FilterToken};

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: String,
}

impl Choice {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Choice { key: key.into(), label: label.into() }
    }
}

/// A sort order: its choice, the labels of its two directions ("Newest
/// first", "Oldest first") and whether it starts descending.
#[derive(Debug, Clone, PartialEq)]
pub struct SortChoice {
    pub choice: Choice,
    pub ascending: String,
    pub descending: String,
    pub descending_by_default: bool,
}

impl SortChoice {
    pub fn new(key: &str, label: &str, ascending: &str, descending: &str, descending_by_default: bool) -> Self {
        SortChoice {
            choice: Choice::new(key, label),
            ascending: ascending.into(),
            descending: descending.into(),
            descending_by_default,
        }
    }

    /// An order that only runs one way ("Best match").
    pub fn one_way(key: &str, label: &str) -> Self {
        SortChoice::new(key, label, "", "", false)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Sort(Vec<SortChoice>),
    /// Exactly one choice; the first is the default.
    Single,
    /// Any number of choices; none is the default.
    Multi,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub key: String,
    pub title: String,
    pub kind: Kind,
    pub choices: Vec<Choice>,
    /// Chips per row in the menu.
    pub columns: i32,
    /// Choices shown before "Show all"; 0 shows every one.
    pub limit: i32,
    /// A multi-choice group whose picks must all match (4K and HDR), not
    /// any of them (genres).
    pub match_all: bool,
    picked: Vec<usize>,
    descending: bool,
}

impl Group {
    pub fn sort(key: &str, title: &str, sorts: Vec<SortChoice>) -> Self {
        let choices = sorts.iter().map(|s| s.choice.clone()).collect();
        let descending = sorts.first().is_some_and(|s| s.descending_by_default);
        Group {
            key: key.into(),
            title: title.into(),
            kind: Kind::Sort(sorts),
            choices,
            columns: 2,
            limit: 0,
            match_all: false,
            picked: vec![0],
            descending,
        }
    }

    pub fn single(key: &str, title: &str, choices: Vec<Choice>) -> Self {
        Group {
            key: key.into(),
            title: title.into(),
            kind: Kind::Single,
            columns: choices.len().clamp(1, 4) as i32,
            choices,
            limit: 0,
            match_all: false,
            picked: vec![0],
            descending: false,
        }
    }

    pub fn multi(key: &str, title: &str, choices: Vec<Choice>) -> Self {
        Group {
            key: key.into(),
            title: title.into(),
            kind: Kind::Multi,
            columns: 3,
            choices,
            limit: 0,
            match_all: false,
            picked: Vec::new(),
            descending: false,
        }
    }

    pub fn columns(mut self, n: i32) -> Self {
        self.columns = n.max(1);
        self
    }

    pub fn limit(mut self, n: i32) -> Self {
        self.limit = n.max(0);
        self
    }

    pub fn match_all(mut self) -> Self {
        self.match_all = true;
        self
    }

    fn is_default(&self) -> bool {
        match self.kind {
            Kind::Multi => self.picked.is_empty(),
            Kind::Single => self.picked == [0],
            Kind::Sort(_) => self.picked == [0] && self.descending == self.default_descending(0),
        }
    }

    fn default_descending(&self, i: usize) -> bool {
        match &self.kind {
            Kind::Sort(s) => s.get(i).is_some_and(|s| s.descending_by_default),
            _ => false,
        }
    }

    fn reset(&mut self) {
        self.picked = if matches!(self.kind, Kind::Multi) { Vec::new() } else { vec![0] };
        self.descending = self.default_descending(0);
    }

    /// Beside a multi-choice group's title: how many are picked, which
    /// tells you a pick is on even when it's past "Show all".
    fn note(&self) -> String {
        match (&self.kind, self.picked.len()) {
            (Kind::Multi, 2) if self.match_all => "Must have both".into(),
            (Kind::Multi, n) if n > 2 && self.match_all => format!("Must have all {n}"),
            (Kind::Multi, n) if n > 0 => format!("{n} selected"),
            // A single pick past "Show all" (a year) is named here.
            (Kind::Single, _) if self.limit > 0 => {
                let picked = self.picked.first().copied().unwrap_or(0);
                match self.choices.get(picked) {
                    Some(c) if picked >= self.limit as usize => c.label.clone(),
                    _ => String::new(),
                }
            }
            _ => String::new(),
        }
    }

    fn directions(&self) -> Vec<SharedString> {
        match &self.kind {
            Kind::Sort(s) => s
                .get(self.picked.first().copied().unwrap_or(0))
                .filter(|s| !s.ascending.is_empty())
                .map(|s| vec![s.ascending.as_str().into(), s.descending.as_str().into()])
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

/// What a menu remembers between visits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Group key to picked choice keys.
    pub picked: BTreeMap<String, Vec<String>>,
    /// Sort group key to descending.
    pub descending: BTreeMap<String, bool>,
}

impl Saved {
    /// Whether both list the same. A group with nothing picked is as good as
    /// none: genres and years join a menu after its first titles.
    pub fn same_picks(&self, other: &Saved) -> bool {
        fn picked(s: &Saved) -> impl Iterator<Item = (&String, &Vec<String>)> {
            s.picked.iter().filter(|(_, v)| !v.is_empty())
        }
        picked(self).eq(picked(other)) && self.descending == other.descending
    }

    /// These picks, plus the ones in `old` for groups this menu didn't have.
    pub fn or_keep(mut self, old: Saved) -> Saved {
        for (k, v) in old.picked {
            self.picked.entry(k).or_insert(v);
        }
        for (k, v) in old.descending {
            self.descending.entry(k).or_insert(v);
        }
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Menu {
    pub groups: Vec<Group>,
}

impl Menu {
    pub fn new(groups: Vec<Group>) -> Self {
        Menu { groups }
    }

    pub fn group(&self, key: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.key == key)
    }

    /// Picks a choice: a sort or single-choice group switches to it (picking
    /// the current single choice again goes back to the default); a
    /// multi-choice group adds or removes it. Returns whether anything
    /// changed.
    pub fn toggle(&mut self, group: usize, choice: usize) -> bool {
        let Some(g) = self.groups.get_mut(group) else { return false };
        if choice >= g.choices.len() {
            return false;
        }
        match g.kind {
            Kind::Multi => {
                if let Some(at) = g.picked.iter().position(|&c| c == choice) {
                    g.picked.remove(at);
                } else {
                    g.picked.push(choice);
                    g.picked.sort_unstable();
                }
            }
            Kind::Single => {
                let next = if g.picked == [choice] { 0 } else { choice };
                if g.picked == [next] {
                    return false;
                }
                g.picked = vec![next];
            }
            Kind::Sort(_) => {
                if g.picked == [choice] {
                    return false;
                }
                g.picked = vec![choice];
                // A new order starts in its natural direction (newest first
                // for dates, A to Z for titles).
                g.descending = g.default_descending(choice);
            }
        }
        true
    }

    /// Picks a choice by its keys, whatever is picked now (a multi-choice
    /// group keeps only it). A sort starts in its natural direction.
    /// Returns whether the group has that choice.
    pub fn pick(&mut self, group: &str, choice: &str) -> bool {
        let Some(g) = self.groups.iter_mut().find(|g| g.key == group) else { return false };
        let Some(at) = g.choices.iter().position(|c| c.key == choice) else { return false };
        g.picked = vec![at];
        g.descending = g.default_descending(at);
        true
    }

    /// Sets a sort group's direction: 0 ascending, 1 descending.
    pub fn set_direction(&mut self, group: usize, direction: i32) -> bool {
        let Some(g) = self.groups.get_mut(group) else { return false };
        if !matches!(g.kind, Kind::Sort(_)) || g.descending == (direction == 1) {
            return false;
        }
        g.descending = direction == 1;
        true
    }

    /// Clears every filter. The sort order stays: it isn't a filter, and
    /// "Clear filters" shouldn't reshuffle the grid.
    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        for g in self.groups.iter_mut().filter(|g| !matches!(g.kind, Kind::Sort(_))) {
            changed |= !g.is_default();
            g.reset();
        }
        changed
    }

    /// Filter groups that narrow the results (sorts don't count).
    pub fn active(&self) -> usize {
        self.groups.iter().filter(|g| !matches!(g.kind, Kind::Sort(_)) && !g.is_default()).count()
    }

    /// The filters that are on, in a line: "Unwatched · Drama, Comedy".
    pub fn summary(&self) -> String {
        self.groups
            .iter()
            .filter(|g| !matches!(g.kind, Kind::Sort(_)) && !g.is_default())
            .map(|g| g.picked.iter().filter_map(|&i| g.choices.get(i)).map(|c| c.label.as_str()).collect::<Vec<_>>().join(", "))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// The picked choice keys of a group (a single-choice group's default
    /// counts as picked).
    pub fn picked(&self, key: &str) -> Vec<&str> {
        self.group(key)
            .map(|g| g.picked.iter().filter_map(|&i| g.choices.get(i)).map(|c| c.key.as_str()).collect())
            .unwrap_or_default()
    }

    /// The picked choice key of a sort or single-choice group.
    pub fn one(&self, key: &str) -> &str {
        self.group(key)
            .and_then(|g| g.picked.first().and_then(|&i| g.choices.get(i)))
            .map(|c| c.key.as_str())
            .unwrap_or("")
    }

    pub fn has(&self, key: &str, choice: &str) -> bool {
        self.picked(key).contains(&choice)
    }

    /// A sort group's picked order and whether it runs descending.
    pub fn sort(&self, key: &str) -> (&str, bool) {
        (self.one(key), self.group(key).is_some_and(|g| g.descending))
    }

    /// The label of a sort or single-choice group's pick, for the menu
    /// button ("Date added").
    pub fn label(&self, key: &str) -> String {
        self.group(key)
            .and_then(|g| g.picked.first().and_then(|&i| g.choices.get(i)))
            .map(|c| c.label.clone())
            .unwrap_or_default()
    }

    /// The order with its direction, for a menu button that has to say
    /// both: "Title · A to Z", "Date added · Newest".
    pub fn sort_label(&self, key: &str) -> String {
        let Some(g) = self.group(key) else { return String::new() };
        let label = self.label(key);
        let dirs = g.directions();
        match dirs.get(usize::from(g.descending)) {
            Some(d) => {
                let d = d.as_str();
                format!("{label} · {}", d.strip_suffix(" first").unwrap_or(d))
            }
            None => label,
        }
    }

    /// Each filter that is on, as (group, choice, label), in menu order:
    /// every pick of a multi-choice group, and a single-choice group's pick
    /// when it isn't the default. Toggling one takes it off again.
    pub fn tokens(&self) -> Vec<(usize, usize, String)> {
        let mut out = Vec::new();
        for (gi, g) in self.groups.iter().enumerate() {
            if matches!(g.kind, Kind::Sort(_)) || g.is_default() {
                continue;
            }
            for &c in &g.picked {
                if let Some(choice) = g.choices.get(c) {
                    out.push((gi, c, choice.label.clone()));
                }
            }
        }
        out
    }

    /// The same for the tags in a screen's bar. `shown` is what is there now:
    /// it is changed in place, so tags that stay keep their place and only a
    /// new one animates in. Gives a model to show instead when it can't be.
    pub fn tokens_ui(&self, shown: &ModelRc<FilterToken>) -> Option<ModelRc<FilterToken>> {
        let new: Vec<FilterToken> =
            self.tokens().into_iter().map(|(g, c, label)| FilterToken { label: label.into(), group: g as i32, choice: c as i32 }).collect();
        match shown.as_any().downcast_ref::<VecModel<FilterToken>>() {
            Some(vec) => {
                sync_tokens(vec, &new);
                None
            }
            None => Some(ModelRc::new(VecModel::from(new))),
        }
    }

    pub fn save(&self) -> Saved {
        let mut s = Saved::default();
        for g in &self.groups {
            s.picked.insert(g.key.clone(), g.picked.iter().filter_map(|&i| g.choices.get(i)).map(|c| c.key.clone()).collect());
            if matches!(g.kind, Kind::Sort(_)) {
                s.descending.insert(g.key.clone(), g.descending);
            }
        }
        s
    }

    /// Restores saved picks. Choices that no longer exist are dropped; a
    /// sort or single-choice group whose pick is gone keeps its default.
    pub fn restore(&mut self, saved: &Saved) {
        for g in &mut self.groups {
            let Some(keys) = saved.picked.get(&g.key) else { continue };
            let found: Vec<usize> = keys.iter().filter_map(|k| g.choices.iter().position(|c| &c.key == k)).collect();
            match g.kind {
                Kind::Multi => {
                    g.picked = found;
                    g.picked.sort_unstable();
                    g.picked.dedup();
                }
                Kind::Single | Kind::Sort(_) => {
                    if let Some(&first) = found.first() {
                        g.picked = vec![first];
                    }
                }
            }
            if matches!(g.kind, Kind::Sort(_)) {
                g.descending = saved
                    .descending
                    .get(&g.key)
                    .copied()
                    .unwrap_or_else(|| g.default_descending(g.picked[0]));
            }
        }
    }

    fn ui_group(g: &Group, choices: ModelRc<FilterChoice>) -> FilterGroup {
        FilterGroup {
            title: g.title.as_str().into(),
            kind: match g.kind {
                Kind::Sort(_) => "sort",
                Kind::Single => "single",
                Kind::Multi => "multi",
            }
            .into(),
            choices,
            columns: g.columns,
            limit: g.limit,
            directions: ModelRc::new(VecModel::from(g.directions())),
            direction: g.descending as i32,
            note: g.note().into(),
        }
    }

    fn ui_choices(g: &Group) -> Vec<FilterChoice> {
        g.choices
            .iter()
            .enumerate()
            .map(|(i, c)| FilterChoice { label: c.label.as_str().into(), selected: g.picked.contains(&i) })
            .collect()
    }

    pub fn to_ui(&self) -> ModelRc<FilterGroup> {
        let groups: Vec<FilterGroup> = self
            .groups
            .iter()
            .map(|g| Self::ui_group(g, ModelRc::new(VecModel::from(Self::ui_choices(g)))))
            .collect();
        ModelRc::new(VecModel::from(groups))
    }

    /// Brings a model made by [`Menu::to_ui`] up to date in place, so an
    /// open menu keeps its scroll position, "Show all" and keyboard cursor.
    /// Replaces the model when the groups or choices themselves changed.
    pub fn update_ui(&self, current: &ModelRc<FilterGroup>) -> Option<ModelRc<FilterGroup>> {
        let same_shape = current.row_count() == self.groups.len()
            && self.groups.iter().enumerate().all(|(i, g)| {
                current.row_data(i).is_some_and(|u| {
                    u.choices.row_count() == g.choices.len()
                        && g.choices.iter().enumerate().all(|(j, c)| u.choices.row_data(j).is_some_and(|uc| uc.label == c.label.as_str()))
                })
            });
        if !same_shape {
            return Some(self.to_ui());
        }
        for (i, g) in self.groups.iter().enumerate() {
            let Some(u) = current.row_data(i) else { continue };
            for (j, c) in Self::ui_choices(g).into_iter().enumerate() {
                if u.choices.row_data(j).as_ref() != Some(&c) {
                    u.choices.set_row_data(j, c);
                }
            }
            let next = Self::ui_group(g, u.choices.clone());
            let dirs_same = next.directions.iter().eq(u.directions.iter());
            if next.direction != u.direction || !dirs_same || next.title != u.title || next.note != u.note {
                current.set_row_data(i, next);
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// The menus of each screen
// ---------------------------------------------------------------------------

/// What a library grid lists, for its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LibraryShape {
    /// Only shows: no "In progress" (shows aren't resumable) and no quality
    /// (that lives on the episodes' files).
    pub series_only: bool,
    /// A collection's or folder's own children rather than a library.
    pub folder: bool,
}

/// Library grid: sort, watched state, favourites, genre, decade, rating and quality.
/// `genres` and `years` come from the server; until they arrive pass the
/// saved picks so a restored filter still applies.
pub fn library_menu(shape: LibraryShape, genres: &[String], years: &[i32]) -> Menu {
    let mut groups = vec![Group::sort(
        "sort",
        "Sort by",
        vec![
            SortChoice::new("title", "Title", "A to Z", "Z to A", false),
            SortChoice::new("added", "Date added", "Oldest first", "Newest first", true),
            SortChoice::new("released", "Release date", "Oldest first", "Newest first", true),
            SortChoice::new("rating", "Rating", "Lowest first", "Highest first", true),
            SortChoice::new("watched", "Last watched", "Longest ago", "Most recent", true),
        ],
    )
    .columns(3)];
    let mut watched = vec![Choice::new("all", "All"), Choice::new("unwatched", "Unwatched"), Choice::new("watched", "Watched")];
    if !shape.series_only {
        watched.insert(2, Choice::new("progress", "In progress"));
    }
    groups.push(Group::single("watched", "Watched", watched).columns(if shape.series_only { 3 } else { 2 }));
    groups.push(
        Group::single("show", "Show", vec![Choice::new("all", "Everything"), Choice::new("favourites", "Favourites")]).columns(2),
    );
    if shape.folder {
        return Menu::new(groups);
    }
    if !genres.is_empty() {
        groups.push(Group::multi("genre", "Genre", genres.iter().map(|g| Choice::new(g.as_str(), g.as_str())).collect()).columns(3).limit(9));
    }
    let decades = kuragari_core::browse::decades(years);
    if !decades.is_empty() {
        groups.push(
            Group::multi("decade", "Released", decades.iter().map(|d| Choice::new(d.to_string(), format!("{d}s"))).collect())
                .columns(4)
                .limit(8),
        );
    }
    groups.push(
        Group::single(
            "rating",
            "Rating",
            vec![Choice::new("any", "Any"), Choice::new("6", "6+"), Choice::new("7", "7+"), Choice::new("8", "8+")],
        )
        .columns(4),
    );
    if !shape.series_only {
        // Both picked means both: a 4K HDR film.
        groups.push(
            Group::multi("quality", "Quality", vec![Choice::new("4k", "4K"), Choice::new("hdr", "HDR")])
                .columns(4)
                .match_all(),
        );
    }
    Menu::new(groups)
}

/// Search: where results come from and what kind they are. Results keep
/// the order they match in, so there is no sort.
pub fn search_menu(requests: bool) -> Menu {
    let mut groups = Vec::new();
    if requests {
        groups.push(Group::single(
            "source",
            "Show",
            vec![Choice::new("all", "All"), Choice::new("library", "In library"), Choice::new("request", "To request")],
        ));
    }
    groups.push(Group::single(
        "type",
        "Type",
        vec![Choice::new("all", "All"), Choice::new("movie", "Movies"), Choice::new("show", "Series")],
    ));
    Menu::new(groups)
}

/// Calendar: the order inside each day, and which sources, types and
/// states show.
pub fn calendar_menu() -> Menu {
    Menu::new(vec![
        Group::sort(
            "sort",
            "Sort each day by",
            vec![
                SortChoice::new("time", "Air time", "Earliest first", "Latest first", false),
                SortChoice::new("title", "Title", "A to Z", "Z to A", false),
            ],
        ),
        Group::multi(
            "source",
            "From",
            vec![Choice::new("anilist", "AniList"), Choice::new("jellyfin", "Jellyfin"), Choice::new("seerr", "Seerr")],
        ),
        Group::multi(
            "type",
            "Type",
            vec![Choice::new("anime", "Anime"), Choice::new("show", "Series"), Choice::new("movie", "Movies")],
        ),
        Group::multi(
            "status",
            "Status",
            vec![Choice::new("airing", "Airing"), Choice::new("available", "In library"), Choice::new("requested", "Requested")],
        ),
    ])
}

/// My list: which half of a list shows, and its order. With `kinds` (AniList
/// has only anime) also what kind of title, and with `both` services whose
/// lists. Its keys are read by `lists::sort_index`, `lists::Kind` and
/// `lists::mine`.
pub fn lists_menu(kinds: bool, both: bool) -> Menu {
    let mut menu = Menu::new(vec![
        Group::sort(
            "sort",
            "Sort by",
            vec![
                SortChoice::new("updated", "Last updated", "Oldest first", "Newest first", true),
                SortChoice::new("title", "Title", "A to Z", "Z to A", false),
                SortChoice::new("score", "Your score", "Lowest first", "Highest first", true),
                SortChoice::new("average", "Average score", "Lowest first", "Highest first", true),
                SortChoice::new("progress", "Progress", "Least watched first", "Most watched first", true),
            ],
        ),
        Group::single(
            "show",
            "Show",
            vec![Choice::new("all", "Everything"), Choice::new("have", "In your library"), Choice::new("missing", "Not in your library")],
        )
        .columns(2),
    ]);
    if kinds {
        menu.groups.push(Group::single(
            "type",
            "Type",
            vec![Choice::new("all", "All"), Choice::new("movie", "Movies"), Choice::new("show", "Series"), Choice::new("anime", "Anime")],
        ));
    }
    if both {
        menu.groups.push(Group::single("from", "From", vec![Choice::new("both", "Both"), Choice::new("anilist", "AniList"), Choice::new("simkl", "Simkl")]));
    }
    menu
}

/// Browsing AniList (`lists::browse`): `years` newest first, and with
/// `searching` the order by best match. Sort keys, formats and genres are
/// read by `lists::browse`.
pub fn browse_menu(years: impl Iterator<Item = i32>, searching: bool) -> Menu {
    let years = std::iter::once(Choice::new("any", "Any year")).chain(years.map(|y| Choice::new(y.to_string(), y.to_string())));
    let mut sorts = vec![
        SortChoice::new("popular", "Popularity", "Least popular first", "Most popular first", true),
        SortChoice::new("trending", "Trending", "Least trending first", "Most trending first", true),
        SortChoice::new("score", "Score", "Lowest first", "Highest first", true),
        SortChoice::new("released", "Release date", "Oldest first", "Newest first", true),
        SortChoice::new("title", "Title", "A to Z", "Z to A", false),
    ];
    if searching {
        sorts.insert(0, SortChoice::one_way("match", "Best match"));
    }
    Menu::new(vec![
        Group::sort(
            "sort",
            "Sort by",
            sorts,
        ),
        Group::single("show", "Show", vec![Choice::new("all", "Everything"), Choice::new("unlisted", "Not on my lists")]),
        Group::multi(
            "format",
            "Format",
            ANIME_FORMATS.map(|(key, label)| Choice::new(key, label)).to_vec(),
        ),
        Group::multi("genre", "Genre", ANIME_GENRES.iter().map(|g| Choice::new(*g, *g)).collect()).limit(9),
        Group::single("year", "Year", years.collect()).columns(4).limit(12),
    ])
}

/// Browsing Simkl (`lists::browse`): `kind` 0 movies, 1 shows, 2 anime;
/// `years` newest first. Simkl's orders run one way, and it takes one genre
/// at a time. While `searching` it takes nothing but the text. Sort keys,
/// formats and genres are read by `lists::browse`.
pub fn simkl_browse_menu(kind: usize, years: impl Iterator<Item = i32>, searching: bool) -> Menu {
    let show = Group::single("show", "Show", vec![Choice::new("all", "Everything"), Choice::new("unlisted", "Not on my lists")]);
    if searching {
        return Menu::new(vec![Group::sort("sort", "Sort by", vec![SortChoice::one_way("match", "Best match")]), show]);
    }
    let any = |label: &str| std::iter::once(Choice::new("any", label));
    let years = any("Any year").chain(years.map(|y| Choice::new(y.to_string(), y.to_string())));
    let genres = SIMKL_GENRES.get(kind).copied().unwrap_or_default();
    let mut groups = vec![
        Group::sort(
            "sort",
            "Sort by",
            vec![
                SortChoice::one_way("trending", "Trending"),
                SortChoice::one_way("popular", "Popularity"),
                SortChoice::one_way("score", "Score"),
                SortChoice::one_way("released", "Release date"),
            ],
        ),
        show,
    ];
    if kind == 2 {
        groups.push(Group::single("format", "Format", any("Any format").chain(SIMKL_FORMATS.map(|(key, label)| Choice::new(key, label))).collect()));
    }
    groups.push(Group::single("genre", "Genre", any("Any genre").chain(genres.iter().map(|g| Choice::new(*g, genre_label(g)))).collect()).columns(3).limit(9));
    groups.push(Group::single("year", "Year", years.collect()).columns(4).limit(12));
    Menu::new(groups)
}

/// Downloads: order, watched state and sync.
pub fn downloads_menu() -> Menu {
    Menu::new(vec![
        Group::sort(
            "sort",
            "Sort by",
            vec![
                SortChoice::new("added", "Date added", "Oldest first", "Newest first", true),
                SortChoice::new("title", "Title", "A to Z", "Z to A", false),
                SortChoice::new("size", "Size", "Smallest first", "Largest first", true),
            ],
        )
        .columns(3),
        Group::single(
            "watched",
            "Watched",
            vec![Choice::new("all", "All"), Choice::new("unwatched", "Unwatched"), Choice::new("progress", "In progress"), Choice::new("watched", "Watched")],
        )
        .columns(2),
        Group::single(
            "sync",
            "Sync",
            vec![Choice::new("all", "All"), Choice::new("synced", "Synced"), Choice::new("manual", "Not synced")],
        )
        .columns(3),
    ])
}

/// The episodes of a season on a show's page. They have no sort of their own:
/// the server's order, or that turned round.
pub fn episodes_menu() -> Menu {
    Menu::new(vec![
        Group::sort("order", "Order", vec![SortChoice::one_way("first", "First to last"), SortChoice::one_way("last", "Last to first")]),
        Group::single(
            "watched",
            "Watched",
            vec![Choice::new("all", "All"), Choice::new("unwatched", "Unwatched"), Choice::new("progress", "In progress"), Choice::new("watched", "Watched")],
        )
        .columns(2),
        Group::multi("only", "Only", vec![Choice::new("downloaded", "Downloaded")]).columns(2),
    ])
}

/// "Hide filler" is in [`episodes_menu`] for a season that `has` some, and as long
/// as it is on. Returns whether that changed the menu.
pub fn offer_hiding_filler(menu: &mut Menu, has: bool) -> bool {
    let at = menu.groups.iter().position(|g| g.key == "hide");
    match at {
        None if has => menu.groups.push(Group::multi("hide", "Hide", vec![Choice::new("filler", "Filler")]).columns(2)),
        Some(at) if !has && menu.groups[at].is_default() => drop(menu.groups.remove(at)),
        _ => return false,
    }
    true
}

/// How many of a bar's tags fit in `width` px (`AppState.tags-fit`), one at
/// least; when not all do there is room left for the "+N".
pub fn tags_fit(tokens: &ModelRc<FilterToken>, width: f32) -> i32 {
    // Asked for from a binding: it is asked again when a tag changes.
    tokens.model_tracker().track_row_count_changes();
    let mut widths = (0..tokens.row_count()).filter_map(|i| tokens.row_data_tracked(i)).map(|t| tag_width(&t.label));
    // The gap after the last one needs no room.
    fit(&mut widths, width + 6.0) as i32
}

/// A tag with the gap after it, on the generous side: nothing here can
/// measure text.
fn tag_width(label: &str) -> f32 {
    // 12 px text; Chinese, Japanese and Korean take a whole em.
    let text: f32 = label.chars().map(|c| if c >= '\u{1100}' { 12.0 } else { 6.8 }).sum();
    text + 34.0 + 6.0
}

fn fit(widths: &mut dyn Iterator<Item = f32>, room: f32) -> usize {
    const MORE: f32 = 56.0;
    let (mut end, mut all, mut with_more) = (0.0, 0, 0);
    for w in widths {
        end += w;
        all += 1;
        if end + MORE <= room {
            with_more = all;
        }
    }
    if end <= room { all } else { with_more.max(1) }
}

/// Makes `vec` read `new`: rows that aren't in it go, missing ones are
/// put in their place, and rows on both sides are left alone.
fn sync_tokens(vec: &VecModel<FilterToken>, new: &[FilterToken]) {
    for i in (0..vec.row_count()).rev() {
        if vec.row_data(i).is_some_and(|t| !new.contains(&t)) {
            vec.remove(i);
        }
    }
    for (i, t) in new.iter().enumerate() {
        if vec.row_data(i).as_ref() != Some(t) {
            vec.insert(i, t.clone());
        }
    }
    while vec.row_count() > new.len() {
        vec.remove(vec.row_count() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Menu {
        Menu::new(vec![
            Group::sort(
                "sort",
                "Sort by",
                vec![
                    SortChoice::new("title", "Title", "A to Z", "Z to A", false),
                    SortChoice::new("added", "Date added", "Oldest first", "Newest first", true),
                ],
            ),
            Group::single("watched", "Watched", vec![Choice::new("all", "All"), Choice::new("unwatched", "Unwatched")]),
            Group::multi("genre", "Genre", vec![Choice::new("Drama", "Drama"), Choice::new("Comedy", "Comedy")]),
        ])
    }

    #[test]
    fn browse_picks_by_key_and_names_a_year_out_of_sight() {
        let mut m = browse_menu((1960..=2027).rev(), false);
        assert!(m.pick("year", "2027"));
        let year = |m: &Menu| m.group("year").unwrap().note();
        assert_eq!(year(&m), "");
        assert!(m.pick("year", "1999"));
        assert_eq!((year(&m).as_str(), m.one("year")), ("1999", "1999"));
        assert!(!m.pick("year", "1900") && !m.pick("nope", "x"));
        m.pick("sort", "score");
        assert_eq!(m.sort("sort"), ("score", true));
    }

    #[test]
    fn best_match_has_no_direction() {
        let mut m = browse_menu(2020..=2021, true);
        assert_eq!((m.sort_label("sort").as_str(), m.group("sort").unwrap().directions().len()), ("Best match", 0));
        m.pick("sort", "title");
        assert_eq!((m.sort_label("sort").as_str(), m.group("sort").unwrap().directions().len()), ("Title · A to Z", 2));
    }

    #[test]
    fn search_keeps_show_without_seerr() {
        let mut with = search_menu(true);
        with.toggle(0, 1); // Show: In library
        // Seerr's results go off, and Type changes meanwhile.
        let mut without = search_menu(false);
        without.restore(&with.save());
        without.toggle(0, 2);
        let saved = without.save().or_keep(with.save());
        let mut back = search_menu(true);
        back.restore(&saved);
        assert_eq!((back.one("source"), back.one("type")), ("library", "show"));
    }

    #[test]
    fn picks_and_counts() {
        let mut m = menu();
        assert_eq!(m.active(), 0);
        assert_eq!(m.sort("sort"), ("title", false));
        assert!(m.toggle(0, 1));
        // Dates start newest first.
        assert_eq!(m.sort("sort"), ("added", true));
        assert!(m.set_direction(0, 0));
        assert_eq!(m.sort("sort"), ("added", false));
        // Sorting isn't a filter.
        assert_eq!(m.active(), 0);

        assert!(m.toggle(1, 1));
        assert_eq!(m.one("watched"), "unwatched");
        // Picking it again goes back to All.
        assert!(m.toggle(1, 1));
        assert_eq!(m.one("watched"), "all");
        assert!(!m.toggle(1, 0));

        m.toggle(2, 1);
        m.toggle(2, 0);
        assert_eq!(m.picked("genre"), ["Drama", "Comedy"]);
        m.toggle(2, 0);
        assert_eq!(m.picked("genre"), ["Comedy"]);
        assert_eq!(m.active(), 1);
        m.toggle(1, 1);
        assert_eq!(m.summary(), "Unwatched · Comedy");
        assert!(!m.toggle(5, 0));
        assert!(!m.toggle(2, 9));
    }

    #[test]
    fn sort_labels_and_tokens() {
        let mut m = library_menu(LibraryShape::default(), &["Drama".into(), "War".into()], &[1994, 2021]);
        assert_eq!(m.sort_label("sort"), "Title · A to Z");
        m.toggle(0, 1);
        assert_eq!(m.sort_label("sort"), "Date added · Newest");
        m.set_direction(0, 0);
        assert_eq!(m.sort_label("sort"), "Date added · Oldest");
        assert!(m.tokens().is_empty());
        m.toggle(1, 1);
        m.toggle(2, 1);
        m.toggle(3, 1);
        m.toggle(3, 0);
        let labels: Vec<_> = m.tokens().into_iter().map(|t| t.2).collect();
        assert_eq!(labels, ["Unwatched", "Favourites", "Drama", "War"]);
        // Toggling a token's choice takes it off.
        let (g, c, _) = m.tokens()[0].clone();
        m.toggle(g, c);
        assert_eq!(m.tokens().len(), 3);
    }

    #[test]
    fn reset_keeps_the_order() {
        let mut m = menu();
        m.toggle(0, 1);
        m.toggle(1, 1);
        m.toggle(2, 0);
        assert!(m.reset());
        assert_eq!(m.active(), 0);
        assert_eq!(m.sort("sort"), ("added", true));
        assert!(!m.reset());
    }

    #[test]
    fn simkl_genres_by_their_names() {
        let label = |kind, key: &str| {
            let mut m = simkl_browse_menu(kind, 2020..=2021, false);
            m.pick("genre", key).then(|| m.label("genre"))
        };
        assert_eq!(label(0, "science-fiction").as_deref(), Some("Science fiction"));
        assert_eq!(label(2, "slice-of-life").as_deref(), Some("Slice of life"));
        assert_eq!(label(0, "slice-of-life"), None, "anime only");
        assert_eq!(label(0, "erotica"), None);
        assert_eq!((simkl_genre(2, "Slice of Life"), simkl_genre(1, "Home and Garden"), simkl_genre(0, "Isekai")), (Some("slice-of-life"), Some("home-and-garden"), None));
    }

    #[test]
    fn library_menus() {
        let full = library_menu(LibraryShape::default(), &["Drama".into()], &[1994, 1999, 2003, 0]);
        let keys: Vec<&str> = full.groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["sort", "watched", "show", "genre", "decade", "rating", "quality"]);
        assert_eq!(full.groups[4].choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["2000s", "1990s"]);

        let shows = library_menu(LibraryShape { series_only: true, folder: false }, &[], &[]);
        let keys: Vec<&str> = shows.groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["sort", "watched", "show", "rating"]);
        assert!(!shows.groups[1].choices.iter().any(|c| c.key == "progress"));

        let folder = library_menu(LibraryShape { series_only: false, folder: true }, &["Drama".into()], &[2001]);
        assert_eq!(folder.groups.len(), 3);
    }

    #[test]
    fn saves_by_key() {
        let mut m = menu();
        m.toggle(0, 1);
        m.set_direction(0, 0);
        m.toggle(1, 1);
        m.toggle(2, 1);
        let saved = m.save();
        let json = serde_json::to_string(&saved).unwrap();
        let back: Saved = serde_json::from_str(&json).unwrap();

        // The genres changed since: Comedy moved, Drama is gone.
        let mut next = Menu::new(vec![
            m.groups[0].clone(),
            m.groups[1].clone(),
            Group::multi("genre", "Genre", vec![Choice::new("Anime", "Anime"), Choice::new("Comedy", "Comedy")]),
        ]);
        next.groups[0].reset();
        next.groups[1].reset();
        next.restore(&back);
        assert_eq!(next.sort("sort"), ("added", false));
        assert_eq!(next.one("watched"), "unwatched");
        assert_eq!(next.picked("genre"), ["Comedy"]);

        // A pick that no longer exists falls back to the default.
        let mut gone = Saved::default();
        gone.picked.insert("watched".into(), vec!["nope".into()]);
        let mut fresh = menu();
        fresh.restore(&gone);
        assert_eq!(fresh.one("watched"), "all");
    }

    #[test]
    fn tokens_update_in_place() {
        let t = |l: &str| FilterToken { label: l.into(), group: 0, choice: 0 };
        let vec = VecModel::from(vec![t("a"), t("b"), t("c")]);
        sync_tokens(&vec, &[t("a"), t("c"), t("d")]);
        assert_eq!(vec.iter().map(|x| x.label.to_string()).collect::<Vec<_>>(), ["a", "c", "d"]);
        sync_tokens(&vec, &[t("x"), t("a")]);
        assert_eq!(vec.iter().map(|x| x.label.to_string()).collect::<Vec<_>>(), ["x", "a"]);
        sync_tokens(&vec, &[]);
        assert_eq!(vec.row_count(), 0);
    }

    #[test]
    fn tags_that_dont_fit_leave_room_for_the_count() {
        let fits = |widths: &[f32], room| fit(&mut widths.iter().copied(), room);
        assert_eq!(fits(&[], 0.0), 0);
        assert_eq!(fits(&[100.0, 100.0], 200.0), 2);
        assert_eq!(fits(&[100.0, 100.0], 199.0), 1);
        assert_eq!(fits(&[100.0, 100.0, 100.0], 256.0), 2);
        assert_eq!(fits(&[100.0, 100.0, 100.0], 255.0), 1);
        // One is always there, however little room.
        assert_eq!(fits(&[170.0, 90.0], 120.0), 1);
    }
}
