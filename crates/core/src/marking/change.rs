//! Changing watched marks by hand, and taking that back: on the server, for
//! the rewatch, for Simkl and AniList and for the downloads. What offers
//! Undo, and for how long, is each app's own.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use jellyfin::{Client, Item, ItemKind};

use super::later::{self, Later};
use super::{Failed, Scope, Was, apply, episodes_for, in_scope, message, never_played, restore, to_change, unmark};
use crate::cards::episode_code;
use crate::downloads::{Before, Downloads, Dropped, Target};
use crate::elsewhere::{self, Looks};
use crate::play::has_file;
use crate::{rewatch, set_back, versions};
use crate::tracking::{any_tracking, on_marked, on_rewatch_undone, on_unmarked, restored};
use crate::versions::ResumePoints;

/// Right after the start, it isn't known yet who is signed in to Simkl and
/// AniList. How long a mark waits for that.
pub const RESTORE_WAIT: Duration = Duration::from_secs(5);

/// Held by whoever changes marks: see [`Host::marking_turn`].
pub type Turn<'a> = tokio::sync::MutexGuard<'a, ()>;

/// The app that marks are changed in.
pub trait Host: Looks + rewatch::Host {
    /// Keeps the downloads of some shows as they are. A mark is taken back as
    /// easily as made, and a deleted file isn't.
    type Hold: Send + 'static;

    /// One change after another, so what Undo goes back to is never half of
    /// the change before.
    fn marking_turn(&self) -> &tokio::sync::Mutex<()>;

    /// Taken before the first mark. `ids`: films, episodes, seasons or shows.
    fn hold(self: &Arc<Self>, ids: &[String]) -> Self::Hold;

    /// Lets go of it, once no answer from before the mark can arrive.
    fn release(self: &Arc<Self>, hold: Self::Hold);

    /// These were marked: what was watched of them offline and says otherwise
    /// isn't sent any more.
    fn drop_unsent(self: &Arc<Self>, ids: &[String], played: bool) -> Dropped;

    /// `id` isn't left anywhere any more.
    fn drop_place(self: &Arc<Self>, id: &str) -> Dropped;

    /// That was undone, for those `undone` says yes to.
    fn unsent_again(self: &Arc<Self>, dropped: &Dropped, undone: impl Fn(&str) -> bool);

    /// Nothing takes the marks back any more: their downloads hear of them.
    fn downloads_marked(self: &Arc<Self>, ids: &[String], played: bool);

    /// These were marked by hand: that counts, not what an Undo that is still
    /// offered would make of it.
    fn marked_again(&self, ids: &[String]);

    /// The downloads, which keep marks while the server is away. Without them
    /// such a mark fails.
    fn downloads(&self) -> Option<&Downloads>;

    /// Some of them aren't watched any more: whether to delete those isn't
    /// asked now.
    fn watching_again(self: &Arc<Self>);

    /// A mark changed them: to be saved and shown.
    fn downloads_changed(self: &Arc<Self>);

    /// The pass that calls [`later::send`] should run soon, if the server is
    /// there.
    fn send_soon(&self);

    /// These downloads were marked watched while the server was away, and it
    /// has the mark now.
    fn newly_watched(self: &Arc<Self>, items: &[Item]);

    /// The next look of [`elsewhere`] tells Simkl and AniList of what is
    /// marked watched here, so nobody else has to.
    fn look_tells(&self) -> bool;
}

/// What changed, for its Undo.
pub struct Marked<H: Host> {
    /// Who marked it. Someone else may be signed in by the time of Undo.
    client: Client,
    pub series: String,
    /// The whole show was marked.
    pub whole: bool,
    pub played: bool,
    /// How many weren't watched before.
    pub left_before: usize,
    episodes: Vec<Was>,
    /// The same as the server had them.
    items: Vec<Item>,
    /// All of them were marked, not just some before it failed.
    done: bool,
    /// Those of which Simkl or AniList would have heard that they were
    /// watched, before they were marked unwatched.
    untold: HashSet<String>,
    /// What was watched offline and says otherwise, which the server isn't
    /// told any more.
    dropped: Dropped,
    rewatch: rewatch::Kept,
    /// What [`elsewhere`] knew of them.
    noted: elsewhere::Kept,
    /// Their downloads as they were.
    downloads: Vec<Before>,
    hold: H::Hold,
}

impl<H: Host> Marked<H> {
    /// Those that were changed, on the server or only here.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.episodes.iter().map(|e| e.id.clone()).collect();
        ids.extend(self.dropped.ids().filter(|id| self.episodes.iter().all(|e| e.id != **id)).cloned());
        ids
    }

    /// Those of [`Self::ids`] that were watched, not only begun.
    fn were_watched(&self) -> Vec<String> {
        let begun = |id: &String| self.episodes.iter().any(|e| e.id == *id && !e.played);
        self.ids().into_iter().filter(|id| !begun(id)).collect()
    }

    /// Who marked it: the server's and the user's id.
    pub fn account(&self) -> Option<(String, String)> {
        self.client.session().map(|s| (s.server_id, s.user_id))
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// All of [`Self::ids`] changed. Else only the server knows which did.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Not those in `ids`, episodes, seasons or shows.
    pub fn forget(&mut self, ids: &[String]) {
        self.retain(|i| !is_in(i, ids));
    }

    fn retain(&mut self, stays: impl Fn(&Item) -> bool) {
        self.items.retain(&stays);
        self.dropped.retain(&stays);
        let ids: HashSet<&str> = self.items.iter().map(|i| i.id.as_str()).collect();
        self.episodes.retain(|e| ids.contains(e.id.as_str()));
        self.downloads.retain(|b| ids.contains(b.id.as_str()));
    }
}

/// `ids` name the title, its season or its show.
pub fn is_in(i: &Item, ids: &[String]) -> bool {
    [Some(&i.id), i.season_id.as_ref(), i.series_id.as_ref()].into_iter().flatten().any(|id| ids.contains(id))
}

/// How [`mark`] ended.
pub enum Outcome<H: Host> {
    /// It already was so.
    Nothing,
    /// With what to say.
    Done(String, Marked<H>),
    /// Some of them changed and couldn't be put back. A clean-up would act on
    /// them, so Undo is offered all the same.
    Partly(Marked<H>),
    /// The server is away: it hears of the mark once it is back.
    Later(Later),
}

/// Marks the episodes of `scope`. The name of a season comes with them.
/// `undo_seconds`: how long Undo will be offered.
pub async fn mark<H: Host>(app: &Arc<H>, client: Client, series: String, scope: Scope, played: bool, undo_seconds: u32) -> jellyfin::Result<Outcome<H>> {
    let _turn = app.marking_turn().lock().await;
    let target = Target::Episodes { series: series.clone(), scope: scope.clone() };
    let now = mark_now(app, client.clone(), series, scope, played, undo_seconds);
    Ok(later::or_keep(app, &client, target, played, now).await?.unwrap_or_else(Outcome::Later))
}

/// [`Failed::left`] is only of a server that is away.
async fn mark_now<H: Host>(app: &Arc<H>, client: Client, series: String, mut scope: Scope, played: bool, undo_seconds: u32) -> Result<Outcome<H>, Failed> {
    let list = episodes_for(&client, &series, &mut scope).await?;
    later::follow(app, &client, &list, &mut scope).await?;
    let title = list.iter().find_map(|e| e.series_name.clone()).unwrap_or_else(|| "the series".into());
    let code = match &scope {
        Scope::UpTo(id) => list.iter().find(|e| e.id == *id).map(episode_code).unwrap_or_default(),
        _ => String::new(),
    };
    // The server can merge copies of a show that are in several folders.
    let mut shows = vec![series.clone()];
    for id in list.iter().filter_map(|e| e.series_id.as_ref()) {
        if !shows.contains(id) {
            shows.push(id.clone());
        }
    }
    let scoped = in_scope(list.clone(), &scope);
    let all: Vec<String> = scoped.iter().map(|e| e.id.clone()).collect();
    let episodes = to_change(scoped, played);
    let changing: HashSet<&str> = episodes.iter().map(|e| e.id.as_str()).collect();
    let items = list.iter().filter(|e| changing.contains(e.id.as_str())).cloned().collect();
    // Both first: a check meanwhile can end the rewatch or clean up.
    let hold = app.hold(&shows);
    let rewatch = rewatch::keep(&**app, &series);
    let _changing = elsewhere::changing();
    restored(RESTORE_WAIT).await;
    let mut marked = Marked {
        whole: scope == Scope::Show,
        left_before: episodes.iter().filter(|e| !e.played).count(),
        noted: elsewhere::keep(),
        done: true,
        untold: HashSet::new(),
        dropped: Dropped::default(),
        downloads: Vec::new(),
        client,
        series,
        played,
        episodes,
        items,
        rewatch,
        hold,
    };
    let done = apply(&marked.client, &marked.episodes, played).await;
    // A page loaded meanwhile may have found nothing left of it.
    rewatch::put_back(&**app, marked.rewatch.clone());
    match done {
        Ok(()) => {
            // Also of those the server has right already: it may not know yet
            // what was watched offline.
            marked.dropped = app.drop_unsent(&all, played);
            let ids = marked.ids();
            if ids.is_empty() {
                app.release(marked.hold);
                return Ok(Outcome::Nothing);
            }
            let message = message(&scope, &title, &code, ids.len(), played);
            app.marked_again(&ids);
            elsewhere::marked(app, &ids, played);
            if played {
                tell_with_undo(app, &now_watched(marked.items.clone()), undo_seconds).await;
                // After that, which counts them for it.
                if matches!(scope, Scope::Show | Scope::All) {
                    rewatch::marked(&**app, std::slice::from_ref(&marked.series), true);
                }
            } else {
                // Undo tells Simkl and AniList of them again.
                marked.items = list.into_iter().filter(|e| ids.contains(&e.id)).collect();
                rewatch::marked(&**app, &ids, false);
                set_back::marked(&**app, &marked.client, &marked.were_watched());
                marked.untold = take_back(app, &ids);
                marked.downloads = app.unwatch_downloads(&ids);
            }
            Ok(Outcome::Done(message, marked))
        }
        // Kept for later. The next look for what was watched finds those that
        // changed already.
        Err(f) if f.error.is_away() && app.downloads().is_some() => {
            app.release(marked.hold);
            Err(f)
        }
        Err(Failed { error, left }) if !left.is_empty() && !matches!(error, jellyfin::Error::Unauthorized) => {
            log::warn!("couldn't mark episodes: {error}");
            marked.done = false;
            elsewhere::marked(app, &marked.ids(), played);
            Ok(Outcome::Partly(marked))
        }
        Err(f) => {
            if !f.left.is_empty() {
                elsewhere::marked(app, &marked.ids(), played);
            }
            app.release(marked.hold);
            Err(f.error.into())
        }
    }
}

/// What to say of [`Outcome::Partly`].
pub fn partly(played: bool) -> String {
    let state = if played { "watched" } else { "unwatched" };
    format!("Couldn't mark them {state}. Some still changed")
}

/// Puts the episodes back as they were. Returns what couldn't be, to be
/// offered again: a clean-up would delete for good what the user wants back.
/// `_turn`: from before `marked` was taken from its offer.
pub async fn undo<H: Host>(app: &Arc<H>, mut marked: Marked<H>, undo_seconds: u32, _turn: Turn<'_>) -> jellyfin::Result<Option<Marked<H>>> {
    let _changing = elsewhere::changing();
    if marked.played {
        // Before the requests, which can take longer than it waits.
        let ids = marked.ids();
        elsewhere::marked(app, &ids, false);
        take_back_marks(app, &ids);
        rewatch::marked(&**app, &ids, false);
    }
    let failed = restore(&marked.client, &marked.episodes).await;
    let left: HashSet<String> = failed.iter().map(|(id, _)| id.clone()).collect();
    let is_back = |id: &str| !left.contains(id);
    // Those that stay unwatched were marked so by hand.
    let (back, stay): (Vec<String>, Vec<String>) = marked.ids().into_iter().partition(|id| is_back(id));
    elsewhere::put_back(app, &marked.noted, &back);
    if marked.played {
        // The next look tells of these.
        elsewhere::marked(app, &stay, true);
        app.unsent_again(&marked.dropped, is_back);
        rewatch::undone(&**app, marked.rewatch.clone(), &back);
        let still: Vec<Item> = marked.items.iter().filter(|i| !is_back(&i.id)).cloned().collect();
        if marked.done {
            tell_with_undo(app, &now_watched(still), undo_seconds).await;
        }
    } else {
        set_back::undone(&**app, &marked.client, &back);
        let (downloads, left_out): (Vec<_>, Vec<_>) = std::mem::take(&mut marked.downloads).into_iter().partition(|b| is_back(&b.id));
        app.downloads_rewatched(&downloads);
        marked.downloads = left_out;
        // After that, which takes them for sent.
        app.unsent_again(&marked.dropped, is_back);
        let again: Vec<Item> = marked.items.iter().filter(|i| marked.untold.contains(&i.id) && is_back(&i.id)).cloned().collect();
        // They may have been played here, so they go whether marks are sent
        // or not.
        restored(RESTORE_WAIT).await;
        tell(app, &again, 0, any_tracking(&app.rules()) == Some(true));
        // After that: what was seen before isn't sent again.
        rewatch::undone(&**app, marked.rewatch.clone(), &back);
        rewatch::marked(&**app, &stay, false);
    }
    marked.retain(|i| left.contains(&i.id));
    match failed.into_iter().next() {
        None => {
            app.release(marked.hold);
            Ok(None)
        }
        Some((_, e @ jellyfin::Error::Unauthorized)) => {
            app.release(marked.hold);
            Err(e)
        }
        Some((_, e)) => {
            log::warn!("couldn't undo a watched mark: {e}");
            Ok(Some(marked))
        }
    }
}

/// Undo is no longer offered: the downloads hear of the marks. Nothing
/// is compared meanwhile ([`elsewhere::changing`]). `_turn`: as for [`undo`].
pub async fn settle<H: Host>(app: &Arc<H>, mut marked: Marked<H>, _turn: Turn<'_>) {
    if !marked.done {
        // Only the server knows which ones changed.
        match marked.client.episodes(&marked.series, None).await {
            Ok(now) => {
                let changed: HashSet<&str> = now.iter().filter(|e| e.played() == marked.played).map(|e| e.id.as_str()).collect();
                marked.retain(|i| changed.contains(i.id.as_str()));
            }
            Err(e) => {
                log::warn!("couldn't look up which episodes were marked: {e}");
                return app.release(marked.hold);
            }
        }
        if marked.played {
            tell_with_undo(app, &now_watched(marked.items.clone()), 0).await;
        } else {
            let ids = marked.ids();
            rewatch::marked(&**app, &ids, false);
            set_back::marked(&**app, &marked.client, &marked.were_watched());
            elsewhere::marked(app, &ids, false);
            take_back(app, &ids);
        }
    }
    app.downloads_marked(&marked.ids(), marked.played);
    app.release(marked.hold);
}

// ----- One title -----------------------------------------------------------

/// One title before its mark changed, for Undo. While this lives its downloads
/// hear nothing of the mark, unless the app tells them.
pub struct One<H: Host> {
    pub id: String,
    /// As it was, unless [`Place::Goes`] or nobody could say.
    pub item: Option<Item>,
    client: Client,
    /// Those that Simkl and AniList are told of by this mark.
    told: Vec<Item>,
    left_at: ResumePoints,
    dropped: Dropped,
    rewatch: rewatch::Kept,
    noted: elsewhere::Kept,
    /// Undo made it unwatched again, though its place may be missing.
    unwatched: bool,
    pub hold: H::Hold,
}

impl<H: Host> One<H> {
    /// Whether it was left part-way.
    pub fn resumes(&self) -> bool {
        !self.left_at.is_empty() || !self.dropped.is_empty()
    }

    /// Who marked it: the server's and the user's id.
    pub fn account(&self) -> Option<(String, String)> {
        self.client.session().map(|s| (s.server_id, s.user_id))
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// It was watched before too, so the mark only took where it was left.
    pub fn was_watched(&self) -> bool {
        self.item.as_ref().is_some_and(Item::played)
    }

    /// The server has it as watched, also after an Undo that failed.
    pub fn is_watched(&self) -> bool {
        !self.unwatched
    }

    /// It is one of `ids`, or an episode of a season or show in there.
    pub fn is_in(&self, ids: &[String]) -> bool {
        ids.contains(&self.id) || self.item.as_ref().is_some_and(|i| is_in(i, ids))
    }
}

/// Whether [`mark_one`] keeps where the title was left. Marking it watched
/// clears that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// No Undo is offered.
    Goes,
    IfKnown,
    /// Without it there would be no way back: then it isn't marked.
    Needed,
}

/// How [`mark_one`] ended.
pub enum MarkedOne<H: Host> {
    Now(One<H>),
    /// As [`Outcome::Later`].
    Later(Later),
}

/// Marks a film, episode, season or show. `undo_seconds`: as for [`mark`].
pub async fn mark_one<H: Host>(app: &Arc<H>, client: Client, id: String, played: bool, place: Place, undo_seconds: u32) -> jellyfin::Result<MarkedOne<H>> {
    // Pressed twice, the second one wins.
    let _turn = app.marking_turn().lock().await;
    let now = async { Ok(mark_one_now(app, client.clone(), id.clone(), played, place, undo_seconds).await?) };
    Ok(later::or_keep(app, &client, Target::One(id.clone()), played, now).await?.map_or_else(MarkedOne::Later, MarkedOne::Now))
}

async fn mark_one_now<H: Host>(app: &Arc<H>, client: Client, id: String, played: bool, place: Place, undo_seconds: u32) -> jellyfin::Result<One<H>> {
    let ids = std::slice::from_ref(&id);
    let item = match place {
        Place::Goes => None,
        Place::IfKnown => client.item(&id).await.ok(),
        Place::Needed => Some(client.item(&id).await?),
    };
    let left_at = match &item {
        Some(item) if place == Place::Needed => ResumePoints::all_of(&client, item).await?,
        Some(item) => ResumePoints::of(&client, item).await,
        None => ResumePoints::default(),
    };
    let hold = app.hold(ids);
    // Until the server has the mark, nothing it says is compared.
    let changing = elsewhere::changing();
    restored(RESTORE_WAIT).await;
    let items = if played && !app.look_tells() { about_to_mark(app, &client, &id).await } else { Vec::new() };
    let rewatch = match item.as_ref().or(items.first()) {
        // An episode belongs to its show's.
        Some(known) => rewatch::keep_for(&**app, known),
        None => rewatch::keep(&**app, &id),
    };
    let mut one = One { id: id.clone(), item, client, told: items, left_at, dropped: Dropped::default(), rewatch, noted: elsewhere::keep(), unwatched: false, hold };
    let was_watched = match played {
        true => one.client.mark_played(&id).await.map(|_| false)?,
        false => unmark(&one.client, &id).await?,
    };
    app.marked_again(ids);
    elsewhere::marked(app, ids, played);
    if played {
        // A page loaded just now may have found nothing left of it.
        rewatch::put_back(&**app, one.rewatch.clone());
        tell(app, &one.told, undo_seconds, sends(app));
        // After that, which counts them for it.
    } else {
        take_back(app, ids);
    }
    rewatch::marked(&**app, ids, played);
    one.dropped = app.drop_unsent(ids, played);
    if !played {
        // The server may not know yet what was watched offline.
        let mut watched: Vec<String> = one.dropped.ids().cloned().collect();
        watched.extend(was_watched.then(|| id.clone()));
        set_back::marked(&**app, &one.client, &watched);
        // Nor is where it was left sent, which the server forgets too.
        one.dropped.extend(app.drop_place(&id));
    }
    drop(changing);
    Ok(one)
}

/// As it was before it was marked watched, at the resume point it had. When
/// that fails it can be tried again. `_turn`: from before `one` was taken from
/// its offer.
pub async fn undo_one<H: Host>(app: &Arc<H>, one: &mut One<H>, undo_seconds: u32, _turn: Turn<'_>) -> jellyfin::Result<()> {
    let _changing = elsewhere::changing();
    if one.unwatched {
        return one.left_at.restore(&one.client).await;
    }
    let ids = std::slice::from_ref(&one.id);
    if one.was_watched() {
        one.left_at.restore(&one.client).await?;
        app.unsent_again(&one.dropped, |_| true);
        rewatch::undone(&**app, one.rewatch.clone(), ids);
        elsewhere::put_back(app, &one.noted, ids);
        return Ok(());
    }
    // Before the requests, which can take longer than it waits.
    take_back_marks(app, ids);
    if let Err(e) = not_watched(&one.client, &one.id, one.item.as_ref()).await {
        // It stays watched, so they are to hear of it after all.
        if sends(app) {
            queue(app, &one.told, undo_seconds);
        }
        return Err(e);
    }
    app.unsent_again(&one.dropped, |_| true);
    rewatch::marked(&**app, ids, false);
    rewatch::undone(&**app, one.rewatch.clone(), ids);
    elsewhere::put_back(app, &one.noted, ids);
    one.unwatched = true;
    one.left_at.restore(&one.client).await
}

/// Makes `id` unwatched, with the date it was last played on in `was`.
async fn not_watched(client: &Client, id: &str, was: Option<&Item>) -> jellyfin::Result<()> {
    let Some(was) = was else { return client.unwatch(id, 0, None).await };
    let date = was.user_data.as_ref().and_then(|u| u.last_played_date.as_deref());
    if date.is_none() {
        return never_played(client, id).await;
    }
    // The date can be of another version, which keeps its own.
    let own = versions::place(was).is_none_or(|at| at == id);
    client.unwatch(id, 0, date.filter(|_| own)).await
}

/// Undo for a rewatch that has just begun: every episode is as it was. If that
/// fails, the rewatch goes on. `noted`: from before it began. `_turn`: as for
/// [`undo`].
pub async fn undo_rewatch<H: Host>(app: &Arc<H>, client: &Client, begun: &rewatch::Started, noted: &elsewhere::Kept, _turn: Turn<'_>) -> jellyfin::Result<()> {
    let _changing = elsewhere::changing();
    rewatch::undo(app, client, begun).await?;
    // What was marked in it since is as before, too, and counts for nothing.
    let ids = begun.changed();
    if !app.look_tells()
        && let Err(e) = on_rewatch_undone(app, &ids, begun.started())
    {
        log::warn!("updating the sync queue: {e}");
    }
    app.marked_again(&ids);
    elsewhere::put_back(app, noted, begun.episodes());
    Ok(())
}

// ----- Simkl and AniList ---------------------------------------------------

/// "Sync what you watched elsewhere", which marks go by too, is on.
pub(super) fn sends(app: &Arc<impl Host>) -> bool {
    Looks::looks_elsewhere(&**app) && any_tracking(&app.rules()) == Some(true)
}

/// Looks up what marking `id` as watched changes, if the services are to hear
/// of it.
async fn about_to_mark(app: &Arc<impl Host>, client: &Client, id: &str) -> Vec<Item> {
    if !sends(app) {
        return Vec::new();
    }
    let mut asked = about(client, id).await;
    if asked.as_ref().is_err_and(jellyfin::Error::is_transient) {
        asked = about(client, id).await;
    }
    // Not known now, the next look for what was watched finds it.
    asked.inspect_err(|e| log::warn!("couldn't look up what is marked watched: {e}")).map(now_watched).unwrap_or_default()
}

/// The title `id`, or the episodes of a season or show.
pub(super) async fn about(client: &Client, id: &str) -> jellyfin::Result<Vec<Item>> {
    let item = client.item(id).await?;
    Ok(match (item.kind, item.series_id.clone()) {
        (ItemKind::Series, _) => client.episodes(id, None).await?,
        (ItemKind::Season, Some(series)) => client.episodes(&series, Some(id)).await?,
        _ => vec![item],
    })
}

/// `items` as they were are all watched now, with an Undo that shows for
/// `undo_seconds`.
async fn tell_with_undo<H: Host>(app: &Arc<H>, items: &[Item], undo_seconds: u32) {
    if app.look_tells() {
        return;
    }
    restored(RESTORE_WAIT).await;
    tell(app, items, undo_seconds, sends(app));
}

/// Queues `items`, all of them now watched, if `sends`, and counts them for a
/// rewatch.
pub(super) fn tell<H: Host>(app: &Arc<H>, items: &[Item], undo_seconds: u32, sends: bool) {
    if items.is_empty() {
        return;
    }
    if sends {
        queue(app, items, undo_seconds);
    }
    // After queueing, which asks what that would be.
    for item in items {
        rewatch::finished(&**app, item);
    }
}

fn queue(app: &Arc<impl Host>, items: &[Item], undo_seconds: u32) {
    if items.is_empty() {
        return;
    }
    if let Err(e) = on_marked(app, items, undo_seconds) {
        log::warn!("couldn't save the marks: {e}");
        app.toast("Marked watched, but your lists couldn't be told", true);
    } else {
        // Sent already, so it isn't news later.
        for item in items {
            elsewhere::finished_here(app, item);
        }
    }
}

/// These are unwatched: what waits to say otherwise isn't sent. Returns those
/// that was about.
pub(super) fn take_back(app: &Arc<impl Host>, ids: &[String]) -> HashSet<String> {
    on_unmarked(app, ids).inspect_err(|e| log::warn!("updating the sync queue: {e}")).unwrap_or_default()
}

/// A mark as watched is undone, so nobody is to hear of it. Where the next
/// look tells of marks, what waits is from before this one, and stays.
fn take_back_marks(app: &Arc<impl Host>, ids: &[String]) {
    if !app.look_tells() {
        take_back(app, ids);
    }
}

/// Of `items`, those that a mark makes watched, as of now.
pub(super) fn now_watched(items: Vec<Item>) -> Vec<Item> {
    items
        .into_iter()
        .filter(|i| matches!(i.kind, ItemKind::Movie | ItemKind::Episode) && !i.played() && has_file(i))
        .map(|mut i| {
            // Played halfway some other day.
            if let Some(user) = &mut i.user_data {
                user.last_played_date = None;
            }
            i
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use jellyfin::UserData;

    use super::*;

    #[test]
    fn a_mark_sends_only_what_it_makes_watched_now() {
        let item = |id: &str, kind, played, last: Option<&str>| Item {
            id: id.into(),
            kind,
            user_data: Some(UserData { played, last_played_date: last.map(str::to_owned), ..UserData::default() }),
            ..Item::default()
        };
        let sent = now_watched(vec![
            item("seen", ItemKind::Episode, true, None),
            item("halfway", ItemKind::Episode, false, Some("2020-01-01T00:00:00Z")),
            item("folder", ItemKind::Folder, false, None),
            item("film", ItemKind::Movie, false, None),
        ]);
        assert_eq!(sent.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["halfway", "film"]);
        assert!(sent.iter().all(|i| crate::tracking::watched_at(i).is_none()), "dated to some other day");
    }
}
