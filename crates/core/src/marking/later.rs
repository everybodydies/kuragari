//! Marks made while the server can't be reached: they are kept
//! ([`KeptMark`]) and sent once it can, before what was played since.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jellyfin::{Client, Item, ItemKind};

use super::change::{Host, RESTORE_WAIT, about, now_watched, sends, take_back, tell};
use super::{AT_ONCE, Failed, Scope, Was, episodes_for, in_scope, is_special, join_all, marked, message, restore, unmark};
use crate::cards::episode_code;
use crate::downloads::{Account, Downloads, Entry, KeptMark, Offer, Target, group_key, is_away, is_of, server_is_away};
use crate::play::has_file;
use crate::tracking::{any_tracking, restored};
use crate::{elsewhere, rewatch, set_back};

/// How long the server gets to say that it is there before a mark is kept for
/// later. One that hangs would hold up each of its requests for half a minute.
const ANSWER_WAIT: Duration = Duration::from_secs(5);
/// The same if it has left something else unanswered already.
const SILENT_WAIT: Duration = Duration::from_secs(2);

/// A mark that waits for the server. While this lives Undo is offered, and it
/// isn't sent: [`Host::send_soon`] after that.
pub struct Later {
    pub message: String,
    client: Client,
    account: Account,
    offer: Offer,
    /// Those of which Simkl or AniList would have heard that they were
    /// watched, before they were marked unwatched.
    untold: HashSet<String>,
    /// Episodes the server changed before it went away, as they were.
    changed: Vec<Was>,
}

/// What to say of a mark that waits. `message`: of one that doesn't.
pub fn waits(message: &str) -> String {
    format!("{message}. It's sent once your server is back")
}

fn store(app: &Arc<impl Host>) -> &store::Store {
    rewatch::Host::store(&**app)
}

fn account_of(client: &Client) -> Option<Account> {
    client.session().map(|s| (s.server_id, s.user_id))
}

/// Makes a mark with `now`, or keeps it for a server that is away.
pub(super) async fn or_keep<T>(
    app: &Arc<impl Host>,
    client: &Client,
    target: Target,
    played: bool,
    now: impl Future<Output = Result<T, Failed>>,
) -> jellyfin::Result<Result<T, Later>> {
    if (has_to_wait(app, client) || app.downloads().is_some() && !answers(client).await)
        && let Some(kept) = keep(app, client, target.clone(), played, Vec::new())
    {
        return Ok(Err(kept));
    }
    match now.await {
        Ok(done) => Ok(Ok(done)),
        Err(f) if f.error.is_away() => keep(app, client, target, played, f.left).map(Err).ok_or(f.error),
        Err(f) => Err(f.error),
    }
}

/// Whether the server is there. Asked before the first change, as a mark that
/// is given up halfway may have arrived.
async fn answers(client: &Client) -> bool {
    let since = Instant::now();
    let wait = if client.reach().is_silent(since) { SILENT_WAIT } else { ANSWER_WAIT };
    let asked = client.reach().ask(since, false);
    match tokio::time::timeout(wait, client.public_info()).await {
        Ok(answer) => {
            let is_there = !answer.is_err_and(|e| e.is_away());
            asked.ended(Instant::now(), is_there);
            is_there
        }
        Err(_) => {
            client.reach().gave_up(since, Instant::now());
            false
        }
    }
}

/// Whether a mark made now can't go to the server: it is away, or an older one
/// still has to go first.
fn has_to_wait(app: &Arc<impl Host>, client: &Client) -> bool {
    let waiting = || app.downloads().zip(account_of(client)).is_some_and(|(list, account)| list.has_kept_marks(&account));
    app.downloads().is_some() && (client.reach().is_gone(Instant::now()) || waiting())
}

/// Keeps a mark until the server is back. `None` if it can't be. `changed`:
/// what the server took of it already, as it was.
fn keep(app: &Arc<impl Host>, client: &Client, target: Target, played: bool, changed: Vec<Was>) -> Option<Later> {
    let (list, account) = app.downloads().zip(account_of(client))?;
    let message = waits(&describe(list, &target, played));
    let kept = list.keep_mark(store(app), &account, target, played, store::unix_now());
    let offer = kept.inspect_err(|e| log::warn!("couldn't keep a mark for later: {e}")).ok()?;
    let ids: Vec<String> = offer.before().iter().map(|e| e.id.clone()).collect();
    // What was watched offline may wait for them too, and they may be there.
    let untold = if played || ids.is_empty() { HashSet::new() } else { take_back(app, &ids) };
    // An Undo from before would put its own state back over this one's.
    app.marked_again(offer.about());
    if !played && offer.before().iter().any(|e| e.played) {
        app.watching_again();
    }
    if !played {
        set_back::marked(&**app, client, &were_watched(&offer, &changed));
    }
    app.downloads_changed();
    Some(Later { message, client: client.clone(), account, offer, untold, changed })
}

/// The downloads that were watched before the mark, and what the server
/// `changed` of it already.
fn were_watched(offer: &Offer, changed: &[Was]) -> Vec<String> {
    let there = changed.iter().filter(|w| w.played).map(|w| &w.id);
    offer.before().iter().filter(|e| e.played).map(|e| &e.id).chain(there).cloned().collect()
}

/// "Marked Meridian as watched", as far as the downloads know its name.
fn describe(list: &Downloads, target: &Target, played: bool) -> String {
    let found = |is: &dyn Fn(&Entry) -> bool| list.with_entries(|es| es.iter().find(|e| is(e)).map(|e| e.item.clone())).flatten();
    match target {
        Target::One(id) => {
            let name = match found(&|e| e.has_version(id)) {
                Some(i) if i.kind == ItemKind::Episode => Some(episode_code(&i)),
                Some(i) => Some(i.name),
                None => found(&|e| is_of(e, id)).and_then(|i| if i.series_id.as_ref() == Some(id) { i.series_name } else { i.season_name }),
            };
            marked(&name.unwrap_or_default(), played)
        }
        Target::Back(_) => "Put back as it was".into(),
        Target::Episodes { scope: Scope::UpTo(id), .. } => {
            let code = found(&|e| e.has_version(id)).map(|i| episode_code(&i)).filter(|c| !c.is_empty());
            let last = code.unwrap_or_else(|| "this episode".into());
            marked(&format!("everything up to {last}"), played)
        }
        Target::Episodes { series, scope } => {
            let title = found(&|e| is_of(e, series)).and_then(|i| i.series_name).unwrap_or_else(|| "the series".into());
            let mut scope = scope.clone();
            if let Scope::Season { id, name, .. } = &mut scope
                && name.is_empty()
            {
                *name = found(&|e| is_of(e, id)).and_then(|i| i.season_name).unwrap_or_else(|| "the season".into());
            }
            let count = if let Scope::Picked(ids) = &scope { ids.len() } else { 0 };
            message(&scope, &title, "", count, played)
        }
    }
}

/// Undo of a mark that wasn't sent yet. False if it is too late.
pub async fn undo<H: Host>(app: &Arc<H>, later: Later) -> bool {
    let _turn = app.marking_turn().lock().await;
    let Some(list) = app.downloads() else { return false };
    if !list.take_back_mark(store(app), &later.offer) {
        return false;
    }
    set_back::undone(&**app, &later.client, &were_watched(&later.offer, &later.changed));
    for was in later.changed {
        list.keep_back(store(app), &later.account, was, store::unix_now());
    }
    let untold = later.offer.before().iter().filter(|e| later.untold.contains(&e.id));
    let again: Vec<Item> = untold.map(|e| at_time(e.item.clone(), e.last_played.clone())).collect();
    restored(RESTORE_WAIT).await;
    tell(app, &again, 0, any_tracking(&app.rules()) == Some(true));
    app.downloads_changed();
    app.check_downloads();
    app.send_soon();
    true
}

fn at_time(mut item: Item, at: Option<String>) -> Item {
    item.user_data.get_or_insert_default().last_played_date = at;
    item
}

/// To be called before a show is started over, which a mark that still waits
/// would undo. Fails if one does.
pub async fn none_left<H: Host>(app: &Arc<H>, client: &Client, series: &str) -> jellyfin::Result<()> {
    send(app, client).await;
    let marks = app.downloads().zip(account_of(client)).map(|(list, account)| list.kept_marks(&account)).unwrap_or_default();
    if marks.is_empty() {
        return Ok(());
    }
    // A mark of an episode that isn't downloaded doesn't know its show.
    let episodes = client.episodes(series, None).await?;
    let waits = marks.iter().any(|m| m.shows().iter().any(|s| s == series) || episodes.iter().any(|e| m.is_about(e)));
    if waits { Err(jellyfin::Error::NotYet("something you marked while your server was away still has to be sent".into())) } else { Ok(()) }
}

/// Sends the marks that waited, the oldest first. To be called before what
/// was played offline goes out, which may be from after them. Returns how many
/// titles changed on the server.
pub async fn send<H: Host>(app: &Arc<H>, client: &Client) -> usize {
    let Some((list, account)) = app.downloads().zip(account_of(client)) else { return 0 };
    if list.kept_marks(&account).first().is_none_or(KeptMark::is_offered) {
        return 0;
    }
    // Without the turn: a mark made meanwhile would wait as long as a server
    // that doesn't answer lets it.
    if client.public_info().await.is_err() {
        return 0;
    }
    let _changing = elsewhere::changing();
    restored(RESTORE_WAIT).await;
    let (mut count, mut any) = (0, false);
    // The shows and films of those that wait on: a later mark of one can't
    // overtake them.
    let mut stuck: HashSet<String> = HashSet::new();
    let mut passed: HashSet<u64> = HashSet::new();
    loop {
        // One made or undone by hand meanwhile gets its turn between them.
        let _turn = app.marking_turn().lock().await;
        let Some(mark) = list.kept_marks(&account).into_iter().find(|m| !passed.contains(&m.number)) else { break };
        passed.insert(mark.number);
        if mark.is_offered() {
            // The next ones may be about the same.
            break;
        }
        let mut shows: HashSet<String> = mark.shows().iter().cloned().collect();
        if !stuck.is_disjoint(&shows) {
            stuck.extend(shows);
            continue;
        }
        let ids = [mark.target.id().to_owned()];
        let found = marked_items(client, list, &account, &mark.target).await;
        // Those the downloads don't know of.
        shows.extend(found.iter().flatten().map(group_key));
        if !stuck.is_disjoint(&shows) {
            stuck.extend(shows);
            continue;
        }
        // An answer from before it may still be on its way.
        let hold = app.hold(&ids);
        let known = found.is_ok();
        let Sent { changed, refused, failed } = match found {
            Ok(items) => send_one(app, client, list, &account, &mark, items).await,
            Err(e) => Sent { failed: Some(e), ..Sent::default() },
        };
        count += changed;
        match failed {
            None => {}
            Some(e) if is_away(client, &e).await => {
                log::debug!("marks wait: the server is away: {e}");
                app.release(hold);
                break;
            }
            Some(e) if e.is_transient() => {
                log::warn!("a mark of {} waits: {e}", ids[0]);
                app.release(hold);
                stuck.extend(shows);
                continue;
            }
            Some(e) => {
                log::warn!("couldn't send a mark of {}: {e}", ids[0]);
                app.toast("Something you marked while your server was away couldn't be sent", true);
            }
        }
        any = true;
        list.mark_done(store(app), mark.number);
        // Or a clean-up would take them for watched.
        list.take_refused(&refused, &account);
        let news = list.with_entries(|es| es.iter().filter(|e| e.seen() && known && mark.news.iter().any(|id| e.has_version(id))).map(|e| e.item.clone()).collect::<Vec<_>>());
        app.newly_watched(&news.unwrap_or_default());
        app.release(hold);
    }
    if any {
        app.downloads_changed();
    }
    count
}

/// What [`send_one`] did.
#[derive(Default)]
struct Sent {
    /// How many titles changed, also if it failed for others.
    changed: usize,
    /// Those that didn't, as the server has them.
    refused: Vec<Item>,
    failed: Option<jellyfin::Error>,
}

/// Sends one of them.
async fn send_one<H: Host>(app: &Arc<H>, client: &Client, list: &Downloads, account: &Account, mark: &KeptMark, items: Vec<Item>) -> Sent {
    let played = mark.played;
    if let Target::Back(was) = &mark.target {
        if items.iter().any(|i| mark.overtaken_by(i)) {
            return Sent::default();
        }
        let mut was = was.clone();
        if let Some(now) = items.first().filter(|i| i.id != was.id) {
            // The version its place was in went with the old file.
            (was.id, was.place) = (now.id.clone(), None);
        }
        let failed = restore(client, std::slice::from_ref(&was)).await.pop().map(|(_, e)| e);
        if failed.is_none() {
            elsewhere::marked(app, [&was.id], played);
        }
        return Sent { changed: usize::from(failed.is_none()), refused: if failed.is_some() { items } else { Vec::new() }, failed };
    }
    let own = |i: &Item| list.tells_watched(&i.id, account);
    // Marked as a whole, by its id: the places in it go too, as on the server.
    let whole = matches!(mark.target, Target::One(_));
    let one = whole && items.len() == 1;
    let left = |i: &&Item| {
        let differs = i.played() != played || (whole && i.user_data.as_ref().is_some_and(|u| u.playback_position_ticks > 0));
        differs && !mark.overtaken_by(i) && !(played && own(i))
    };
    let at = crate::dates::text(mark.at);
    let series = mark.target.id();
    let kept = rewatch::keep(&**app, series);
    let mut done: Vec<Item> = Vec::new();
    let mut refused: Vec<Item> = Vec::new();
    let mut failed: Option<jellyfin::Error> = None;
    let to_send: Vec<Item> = items.iter().filter(left).cloned().collect();
    for chunk in to_send.chunks(AT_ONCE) {
        let calls = chunk.iter().map(|i| {
            let (client, id, at) = (client.clone(), i.id.clone(), at.clone());
            let last = i.user_data.as_ref().and_then(|u| u.last_played_date.clone());
            async move {
                if played {
                    // Or the server would date its first play to now.
                    client.mark_played_at(&id, at.as_deref().filter(|_| last.is_none())).await.map(drop)
                } else if one {
                    unmark(&client, &id).await.map(drop)
                } else {
                    client.unwatch(&id, 0, last.as_deref()).await
                }
            }
        });
        for (item, sent) in chunk.iter().zip(join_all(calls.collect()).await) {
            match sent {
                Ok(()) => done.push(item.clone()),
                // One of many that has just gone.
                Err(jellyfin::Error::NotFound(_)) if !one => {}
                Err(e) => {
                    refused.push(item.clone());
                    // One that may work another time keeps the mark.
                    let worse = |f: &jellyfin::Error| server_is_away(f) || (f.is_transient() && !server_is_away(&e));
                    if !failed.as_ref().is_some_and(worse) {
                        failed = Some(e);
                    }
                }
            }
        }
        // One it refuses doesn't hold up the others.
        if failed.as_ref().is_some_and(server_is_away) {
            break;
        }
    }
    let ids: Vec<String> = done.iter().map(|i| i.id.clone()).collect();
    app.marked_again(&ids);
    elsewhere::marked(app, &ids, played);
    if played {
        rewatch::put_back(&**app, kept);
        if !app.look_tells() {
            let news = now_watched(done).into_iter().map(|i| at_time(i, at.clone())).collect::<Vec<_>>();
            tell(app, &news, 0, sends(app));
        }
        let all = matches!(mark.target, Target::One(_) | Target::Episodes { scope: Scope::Show | Scope::All, .. });
        if all && failed.is_none() {
            rewatch::over_since(&**app, series, mark.at);
        }
    } else {
        // Not those seen to the end again since.
        let over: Vec<String> = items.iter().filter(|i| !mark.overtaken_by(i) && !own(i)).map(|i| i.id.clone()).collect();
        rewatch::marked(&**app, &over, false);
        let watched: Vec<String> = done.iter().filter(|i| i.played()).map(|i| i.id.clone()).collect();
        set_back::marked(&**app, client, &watched);
        take_back(app, &over);
    }
    Sent { changed: ids.len(), refused, failed }
}

/// Downloaded episodes that `scope` names and that aren't in `episodes`, the
/// show's: their file may have been replaced by one with a new id. Of several
/// picked, one that is gone doesn't hold up the others.
async fn follow_replaced(client: &Client, list: &Downloads, account: &Account, episodes: &[Item], scope: &mut Scope) -> jellyfin::Result<()> {
    let missing = |id: &String| !episodes.iter().any(|e| e.id == *id);
    match scope {
        Scope::Picked(ids) => {
            for id in ids.iter_mut().filter(|id| missing(id)) {
                if let Some(now) = list.title_now(client, id, account).await? {
                    *id = now.id;
                }
            }
        }
        Scope::UpTo(last) if missing(last) => {
            let now = list.title_now(client, last, account).await?;
            *last = now.ok_or_else(|| jellyfin::Error::NotFound(last.clone()))?.id;
        }
        _ => {}
    }
    Ok(())
}

/// The same for a mark that goes out at once.
pub(super) async fn follow(app: &Arc<impl Host>, client: &Client, episodes: &[Item], scope: &mut Scope) -> jellyfin::Result<()> {
    match app.downloads().zip(account_of(client)) {
        Some((list, account)) => follow_replaced(client, list, &account, episodes, scope).await,
        None => Ok(()),
    }
}

/// What a mark is about, as the server has it now: only what has a file.
async fn marked_items(client: &Client, list: &Downloads, account: &Account, target: &Target) -> jellyfin::Result<Vec<Item>> {
    let mut items = match target {
        Target::One(id) | Target::Back(Was { id, .. }) => match about(client, id).await {
            // Its file may have been replaced by one with another name.
            Err(gone @ jellyfin::Error::NotFound(_)) => vec![list.title_now(client, id, account).await?.ok_or(gone)?],
            // A season's list also has the specials that belong between its
            // episodes.
            found => {
                let mut items = found?;
                if items.iter().any(|i| i.season_id.as_ref() == Some(id)) {
                    let special = items.iter().all(is_special);
                    items.retain(|i| is_special(i) == special);
                }
                items
            }
        },
        Target::Episodes { series, scope } => {
            let mut scope = scope.clone();
            let episodes = episodes_for(client, series, &mut scope).await?;
            follow_replaced(client, list, account, &episodes, &mut scope).await?;
            in_scope(episodes, &scope)
        }
    };
    if items.len() > 1 {
        items.retain(has_file);
    }
    Ok(items)
}
