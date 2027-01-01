//! `GET /Items` query builder.

use crate::models::{ImageType, ItemKind};

/// Fields requested by default for list views. Detail pages use `item()`,
/// which returns everything.
pub const DEFAULT_FIELDS: &[&str] = &[
    "Overview",
    "ProviderIds",
    "PrimaryImageAspectRatio",
    "Genres",
    "ParentId",
    "DateCreated",
    "ChildCount",
    "RecursiveItemCount",
];

/// Sort keys (`ItemSortBy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SortBy {
    Default,
    SortName,
    Name,
    DateCreated,
    DatePlayed,
    PremiereDate,
    ProductionYear,
    CommunityRating,
    CriticRating,
    OfficialRating,
    Runtime,
    PlayCount,
    Random,
    IndexNumber,
    ParentIndexNumber,
    SeriesSortName,
    DateLastContentAdded,
    SeriesDatePlayed,
}

impl SortBy {
    pub fn as_str(self) -> &'static str {
        match self {
            SortBy::Default => "Default",
            SortBy::SortName => "SortName",
            SortBy::Name => "Name",
            SortBy::DateCreated => "DateCreated",
            SortBy::DatePlayed => "DatePlayed",
            SortBy::PremiereDate => "PremiereDate",
            SortBy::ProductionYear => "ProductionYear",
            SortBy::CommunityRating => "CommunityRating",
            SortBy::CriticRating => "CriticRating",
            SortBy::OfficialRating => "OfficialRating",
            SortBy::Runtime => "Runtime",
            SortBy::PlayCount => "PlayCount",
            SortBy::Random => "Random",
            SortBy::IndexNumber => "IndexNumber",
            SortBy::ParentIndexNumber => "ParentIndexNumber",
            SortBy::SeriesSortName => "SeriesSortName",
            SortBy::DateLastContentAdded => "DateLastContentAdded",
            SortBy::SeriesDatePlayed => "SeriesDatePlayed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortOrder {
    #[default]
    Ascending,
    Descending,
}

impl SortOrder {
    pub fn as_str(self) -> &'static str {
        match self {
            SortOrder::Ascending => "Ascending",
            SortOrder::Descending => "Descending",
        }
    }
}

/// Item filters (`ItemFilter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ItemFilter {
    IsFolder,
    IsNotFolder,
    IsUnplayed,
    IsPlayed,
    IsFavorite,
    IsResumable,
}

impl ItemFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemFilter::IsFolder => "IsFolder",
            ItemFilter::IsNotFolder => "IsNotFolder",
            ItemFilter::IsUnplayed => "IsUnplayed",
            ItemFilter::IsPlayed => "IsPlayed",
            ItemFilter::IsFavorite => "IsFavorite",
            ItemFilter::IsResumable => "IsResumable",
        }
    }
}

/// Parameters for [`Client::items`](crate::Client::items).
///
/// ```
/// use jellyfin::{ItemsQuery, ItemKind, SortBy, SortOrder, ItemFilter};
/// let q = ItemsQuery::new()
///     .parent("library-id")
///     .types([ItemKind::Movie])
///     .recursive(true)
///     .sort([SortBy::SortName], SortOrder::Ascending)
///     .filter(ItemFilter::IsUnplayed)
///     .page(0, 50);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ItemsQuery {
    pub parent_id: Option<String>,
    pub include_item_types: Vec<ItemKind>,
    pub exclude_item_types: Vec<ItemKind>,
    pub recursive: Option<bool>,
    pub sort_by: Vec<SortBy>,
    pub sort_order: Option<SortOrder>,
    pub filters: Vec<ItemFilter>,
    pub start_index: Option<u32>,
    pub limit: Option<u32>,
    pub search_term: Option<String>,
    pub name_starts_with: Option<String>,
    /// Only items that sort before this (`nameLessThan`).
    pub name_less_than: Option<String>,
    pub genres: Vec<String>,
    pub years: Vec<i32>,
    pub ids: Vec<String>,
    /// Only items these people are credited on (`personIds`).
    pub person_ids: Vec<String>,
    pub is_played: Option<bool>,
    pub is_favorite: Option<bool>,
    /// Without what the server only knows of and has no file for
    /// (`excludeLocationTypes`). Unlike an item's own `location_type`, this
    /// keeps the seasons of a show without season folders.
    pub without_missing: bool,
    /// Films and shows that are in a collection, where the server shows only
    /// the collection (`collapseBoxSetItems`, a setting of the server).
    pub no_collections: bool,
    /// Only items whose video is 4K (`is4K`).
    pub is_4k: Option<bool>,
    /// Only items rated at least this (`minCommunityRating`, 0 to 10).
    pub min_community_rating: Option<f64>,
    /// ISO 8601 bounds on the premiere (air) date.
    pub min_premiere_date: Option<String>,
    pub max_premiere_date: Option<String>,
    /// Only what the server saved since then (ISO 8601): see `unchanged.rs`.
    pub min_date_last_saved: Option<String>,
    /// `None` uses [`DEFAULT_FIELDS`].
    pub fields: Option<Vec<String>>,
    pub enable_user_data: bool,
    pub image_type_limit: Option<u32>,
    pub enable_image_types: Vec<ImageType>,
    pub enable_total_record_count: bool,
    /// A page shows it: see [`Client::remembered`](crate::Client::remembered).
    /// Not sent.
    pub for_page: bool,
}

impl Default for ItemsQuery {
    fn default() -> Self {
        Self {
            parent_id: None,
            include_item_types: Vec::new(),
            exclude_item_types: Vec::new(),
            recursive: None,
            sort_by: Vec::new(),
            sort_order: None,
            filters: Vec::new(),
            start_index: None,
            limit: None,
            search_term: None,
            name_starts_with: None,
            name_less_than: None,
            genres: Vec::new(),
            years: Vec::new(),
            ids: Vec::new(),
            person_ids: Vec::new(),
            is_played: None,
            is_favorite: None,
            without_missing: false,
            no_collections: false,
            is_4k: None,
            min_community_rating: None,
            min_premiere_date: None,
            max_premiere_date: None,
            min_date_last_saved: None,
            fields: None,
            enable_user_data: true,
            image_type_limit: Some(1),
            enable_image_types: vec![
                ImageType::Primary,
                ImageType::Backdrop,
                ImageType::Thumb,
                ImageType::Logo,
            ],
            enable_total_record_count: true,
            for_page: false,
        }
    }
}

impl ItemsQuery {
    pub fn new() -> Self {
        Self::default()
    }

    /// The answer is remembered for while the server is away.
    pub fn for_page(mut self) -> Self {
        self.for_page = true;
        self
    }

    pub fn parent(mut self, id: impl Into<String>) -> Self {
        self.parent_id = Some(id.into());
        self
    }

    pub fn types(mut self, kinds: impl IntoIterator<Item = ItemKind>) -> Self {
        self.include_item_types = kinds.into_iter().collect();
        self
    }

    pub fn exclude_types(mut self, kinds: impl IntoIterator<Item = ItemKind>) -> Self {
        self.exclude_item_types = kinds.into_iter().collect();
        self
    }

    pub fn recursive(mut self, yes: bool) -> Self {
        self.recursive = Some(yes);
        self
    }

    pub fn sort(mut self, by: impl IntoIterator<Item = SortBy>, order: SortOrder) -> Self {
        self.sort_by = by.into_iter().collect();
        self.sort_order = Some(order);
        self
    }

    pub fn filter(mut self, f: ItemFilter) -> Self {
        if !self.filters.contains(&f) {
            self.filters.push(f);
        }
        self
    }

    pub fn page(mut self, start_index: u32, limit: u32) -> Self {
        self.start_index = Some(start_index);
        self.limit = Some(limit);
        self
    }

    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn search(mut self, term: impl Into<String>) -> Self {
        self.search_term = Some(term.into());
        self
    }

    pub fn name_starts_with(mut self, prefix: impl Into<String>) -> Self {
        self.name_starts_with = Some(prefix.into());
        self
    }

    pub fn name_less_than(mut self, name: impl Into<String>) -> Self {
        self.name_less_than = Some(name.into());
        self
    }

    pub fn genres(mut self, genres: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.genres = genres.into_iter().map(Into::into).collect();
        self
    }

    pub fn years(mut self, years: impl IntoIterator<Item = i32>) -> Self {
        self.years = years.into_iter().collect();
        self
    }

    pub fn without_missing(mut self) -> Self {
        self.without_missing = true;
        self
    }

    pub fn is_4k(mut self, yes: bool) -> Self {
        self.is_4k = Some(yes);
        self
    }

    pub fn min_community_rating(mut self, rating: f64) -> Self {
        self.min_community_rating = Some(rating);
        self
    }

    pub fn ids(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.ids = ids.into_iter().map(Into::into).collect();
        self
    }

    /// Only items a person is credited on, in front of the camera or behind it.
    pub fn person(mut self, id: impl Into<String>) -> Self {
        self.person_ids = vec![id.into()];
        self
    }

    /// Only items that premiered (aired) from `min` to `max`, ISO 8601
    /// (`2026-12-21T00:00:00Z`).
    pub fn premiered_between(mut self, min: impl Into<String>, max: impl Into<String>) -> Self {
        self.min_premiere_date = Some(min.into());
        self.max_premiere_date = Some(max.into());
        self
    }

    pub fn fields(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.fields = Some(fields.into_iter().map(Into::into).collect());
        self
    }

    /// Query-string pairs (without `userId`, which the client adds).
    pub fn to_pairs(&self) -> Vec<(&'static str, String)> {
        let mut q: Vec<(&'static str, String)> = Vec::new();
        let join = |v: &mut dyn Iterator<Item = String>| v.collect::<Vec<_>>().join(",");
        if let Some(p) = &self.parent_id {
            q.push(("parentId", p.clone()));
        }
        if !self.include_item_types.is_empty() {
            let mut it = self.include_item_types.iter().map(|k| k.as_str().to_owned());
            q.push(("includeItemTypes", join(&mut it)));
        }
        if !self.exclude_item_types.is_empty() {
            let mut it = self.exclude_item_types.iter().map(|k| k.as_str().to_owned());
            q.push(("excludeItemTypes", join(&mut it)));
        }
        if let Some(r) = self.recursive {
            q.push(("recursive", r.to_string()));
        }
        if !self.sort_by.is_empty() {
            let mut it = self.sort_by.iter().map(|s| s.as_str().to_owned());
            q.push(("sortBy", join(&mut it)));
        }
        if let Some(o) = self.sort_order {
            q.push(("sortOrder", o.as_str().to_owned()));
        }
        if !self.filters.is_empty() {
            let mut it = self.filters.iter().map(|f| f.as_str().to_owned());
            q.push(("filters", join(&mut it)));
        }
        if let Some(s) = self.start_index {
            q.push(("startIndex", s.to_string()));
        }
        if let Some(l) = self.limit {
            q.push(("limit", l.to_string()));
        }
        if let Some(t) = &self.search_term {
            q.push(("searchTerm", t.clone()));
        }
        if let Some(t) = &self.name_starts_with {
            q.push(("nameStartsWith", t.clone()));
        }
        if let Some(t) = &self.name_less_than {
            q.push(("nameLessThan", t.clone()));
        }
        if !self.genres.is_empty() {
            // Genre names may contain commas; Jellyfin uses '|' here.
            q.push(("genres", self.genres.join("|")));
        }
        if !self.years.is_empty() {
            let mut it = self.years.iter().map(i32::to_string);
            q.push(("years", join(&mut it)));
        }
        if !self.ids.is_empty() {
            q.push(("ids", self.ids.join(",")));
        }
        if !self.person_ids.is_empty() {
            q.push(("personIds", self.person_ids.join(",")));
        }
        if let Some(p) = self.is_played {
            q.push(("isPlayed", p.to_string()));
        }
        if let Some(f) = self.is_favorite {
            q.push(("isFavorite", f.to_string()));
        }
        if self.without_missing {
            q.push(("excludeLocationTypes", "Virtual".to_owned()));
        }
        if self.no_collections {
            q.push(("collapseBoxSetItems", "false".to_owned()));
        }
        if let Some(k) = self.is_4k {
            q.push(("is4K", k.to_string()));
        }
        if let Some(r) = self.min_community_rating {
            q.push(("minCommunityRating", r.to_string()));
        }
        if let Some(d) = &self.min_premiere_date {
            q.push(("minPremiereDate", d.clone()));
        }
        if let Some(d) = &self.max_premiere_date {
            q.push(("maxPremiereDate", d.clone()));
        }
        if let Some(d) = &self.min_date_last_saved {
            q.push(("minDateLastSaved", d.clone()));
        }
        let fields = match &self.fields {
            Some(f) => f.join(","),
            None => DEFAULT_FIELDS.join(","),
        };
        if !fields.is_empty() {
            q.push(("fields", fields));
        }
        q.push(("enableUserData", self.enable_user_data.to_string()));
        if let Some(l) = self.image_type_limit {
            q.push(("imageTypeLimit", l.to_string()));
        }
        if !self.enable_image_types.is_empty() {
            let mut it = self.enable_image_types.iter().map(|k| k.as_str().to_owned());
            q.push(("enableImageTypes", join(&mut it)));
        }
        q.push((
            "enableTotalRecordCount",
            self.enable_total_record_count.to_string(),
        ));
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs() {
        let q = ItemsQuery::new()
            .parent("p1")
            .types([ItemKind::Movie, ItemKind::Series])
            .recursive(true)
            .sort([SortBy::SortName, SortBy::ProductionYear], SortOrder::Descending)
            .filter(ItemFilter::IsUnplayed)
            .page(100, 50);
        let p = q.to_pairs();
        let get = |k: &str| p.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("parentId"), Some("p1"));
        assert_eq!(get("includeItemTypes"), Some("Movie,Series"));
        assert_eq!(get("recursive"), Some("true"));
        assert_eq!(get("sortBy"), Some("SortName,ProductionYear"));
        assert_eq!(get("sortOrder"), Some("Descending"));
        assert_eq!(get("filters"), Some("IsUnplayed"));
        assert_eq!(get("startIndex"), Some("100"));
        assert_eq!(get("limit"), Some("50"));
        assert!(get("fields").is_some_and(|f| f.contains("Overview")));
        assert_eq!(get("is4K"), None);

        let q = ItemsQuery::new()
            .genres(["Drama", "Science Fiction"])
            .years([1990, 1991])
            .is_4k(true)
            .without_missing()
            .min_community_rating(7.0);
        let p = q.to_pairs();
        let get = |k: &str| p.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("genres"), Some("Drama|Science Fiction"));
        assert_eq!(get("years"), Some("1990,1991"));
        assert_eq!(get("is4K"), Some("true"));
        assert_eq!(get("excludeLocationTypes"), Some("Virtual"));
        assert_eq!(get("minCommunityRating"), Some("7"));
        assert_eq!(get("minPremiereDate"), None);
        let q = ItemsQuery::new().premiered_between("2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        let p = q.to_pairs();
        let get = |k: &str| p.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("minPremiereDate"), Some("2026-12-01T00:00:00Z"));
        assert_eq!(get("maxPremiereDate"), Some("2027-01-01T00:00:00Z"));
    }
}
