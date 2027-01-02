# Tracking

Code: `crates/core/src/tracking/`, `crates/core/src/elsewhere.rs`, `crates/trackers/`, `crates/animemap/`

How what was watched reaches Simkl, AniList and MyAnimeList. How their lists are shown is
in [lists.md](lists.md).

## What core does

`tracking` is Simkl, AniList and MyAnimeList: sign-in (`signin.rs`, `keychain.rs`),
turning a finished item into queue entries (`matching.rs`, `scrobble.rs`), the queue
worker (`worker.rs`), ratings, Fix match and the status lines. `state.rs` holds the
clients they share. A status lookup answers with a `Stand` for each service (`status.rs`),
so that "didn't answer" and "isn't on a list" stay apart: a page hands in the lines it
shows, and one stays while its service is silent, if it is about the same entry. A score
that still waits to be sent shows in it. The app around it implements `Host` (`host.rs`):
its store, runtime and Jellyfin client, what Settings says, and `tell`, which gets the
news a screen may show. `match_fixes` keeps the matches corrected by hand: per movie or
season, the entry to use or "don't track". Everything that resolves a title for a tracker
asks there first. `matches` has the rules of Fix match: what a title goes by now, where a
season starts in a result, and saving the choice. `elsewhere` finds what was watched
without Kuragari's player (see [From watched to sent](#from-watched-to-sent)); an app
implements `Looks` for it. `rating_offer` decides when a finished film or season is worth
asking about. `songs` (`crates/core/src/songs.rs`) finds the openings and endings of an
anime at AnimeThemes, which goes by the same AniList ids. It is asked when someone
opens Songs, and with "Show songs while playing" for what plays and for downloads
(`fill_songs`). `known_anime` decides from what is known already whether a title is anime.
`songs/playing.rs` picks the one opening and ending of an episode, or none where two may
be it, and says when the player shows them.
`reuse` keeps answers from the trackers for a while, shared by callers that
ask at once.

The client IDs of Kuragari's apps on Simkl and AniList stand in `tracking.rs`, so every
build of both apps has them. The user's own goes before them, and is what the settings
keep: who signed in with one before stays signed in with it. Whoever builds Kuragari with
changes should register apps of their own and set `KURAGARI_SIMKL_CLIENT_ID` and
`KURAGARI_ANILIST_CLIENT_ID` for the build; set but empty, the user has to enter one, as
always for MyAnimeList.

AniList's ids are the common key for anime, also on MyAnimeList. `anilist_client()`
is the client that reads: AniList's when it is connected, otherwise the one for
MyAnimeList. `anime_client(service)` is one service's own, for what changes
something. `EntryId::AniList` names an anime on both; on whose list it is edited
is a `Service` beside it (`edited_on`), and a card that means MyAnimeList's entry
starts with `mal:`.

## Filler episodes

`filler` in core says which episodes are filler, from lists that come with the app
(`crates/core/src/filler/`), so nothing is asked and no service has to be connected. An
episode's entry and number on AniList come from the same mapping as for tracking, corrected
matches included; one that can't be placed stays unmarked, also where that takes counting
through a season that the library doesn't have. Where only some episodes of an earlier
season are missing, they are counted as for tracking (`absolute_episode`): the library can't
say that its last ones are missing. The list names its shows on TheTVDB and TMDB, so
the anime lists aren't loaded for others. A show's marks are kept for a day, with the
corrected matches they are for.

The list is [FillerLists](https://fillerlists.com/data), made from fan wikis and Wikipedia.
Anime Filler List has more shows but doesn't say that its data may be used, and most other
lists copy it. AniFillerPedia's is for non-commercial use only, which doesn't fit the GPL.
A second list goes into `LISTS` as a file of its own, and is only asked for the anime that
the first doesn't have. FillerLists doesn't mark recaps.

## From watched to sent

1. `tracking::on_finished` resolves what each connected service needs:
   Simkl gets a `MediaRef` built from the item and its series' provider
   ids; AniList and MyAnimeList get an AniList media id and episode from
   `animemap`, which MyAnimeList's client turns into its own. A match
   corrected by hand (`match_fixes`) replaces either; saving one matches
   waiting updates again and lets sent ones be sent again on a rewatch.
2. One queue entry per service goes into the store with a dedupe key, so
   stopping at the credits and later finishing the same episode scrobbles once.
   Changing the entry in the list editor or disconnecting the service lets it be
   sent again.
3. A single worker task drains due entries whenever something is enqueued,
   otherwise it sleeps until the next retry (at most 15 minutes). 401 keeps
   the entry until the user signs in again, 429 pauses that service, other
   retryable errors back off. An update still to be matched also waits: for a
   new Jellyfin sign-in, for the account it was watched with (30 days), and for
   a tracker whose sign-in has expired, while the other ones get their part.
4. Once that tracker is signed in to again, what waited is matched, and nothing
   goes there while a message offers Undo (`signed_out.rs`). Undo drops it
   before it is sent, because the services can't put an entry back exactly as it
   was. Ratings and list changes that waited aren't part of the offer. Signed in
   to as somebody else, none of it is sent, and nothing goes there until the
   service has said who it is. Disconnecting drops it, which the card also
   offers while the sign-in has expired.

While Jellyfin is away an episode still goes out at once, by the series saved with
its download (`Host::kept_series`), but only to the entry it would get with
Jellyfin (`enqueue_finished`). It waits for each service that needs one of these:

- a series read from the server in the last 7 days (`KeptSeries::is_current`; the
  apps read each once a day while they can). A match corrected by hand is on the
  device, so it needs none.
- the episode list, which places later seasons of shows the lists number throughout.
- anime lists whose last daily check worked, or AniList's own id on the episode.
- its library, if one is switched off for that service. This goes for a movie too.
- the account it was watched with, or a new sign-in.

The list editor sends directly. If that fails because the service is down
(`Error::is_retryable`), the change waits in the same queue
(`tracking/list_changes.rs` in `crates/core`), one per title:

- It is kept as what the editor started from and what the user made of it, not
  as a request. The worker reads the entry first and puts only the fields the
  user changed onto what is there by then, so nothing done elsewhere meanwhile
  is undone: an episode watched since stays, and a title with one isn't
  removed.
- With the service down the editor opens with what the lists said last
  (`unread`). It leaves out the dates, rewatches and notes then, because it
  can't show what they are.
- Lists read again show the waiting changes on top, and since the service
  answers, those are sent at once (`service_answers`) rather than at their next
  retry, which can be hours away.
- It goes out with the watched updates of its title in the order they happened
  (`in_order` in `tracking/worker.rs`), and waits if an earlier one fails.

AniList's dates go along with these updates, as days in local time: the start
is the day the entry's first episode was watched, the finish the day of the
latest one when an update completes it. An update reads the entry first
anyway, so this costs no request. Dates already there are sent back as they
are. Without the first episode at hand (begun before, or in the middle) the
start stays empty, and a rewatch adds no dates. An entry that is completed
already gets them only if AniList says it was added around the time of
watching: a rating can get there first.

Simkl keeps rewatches as sessions beside the first watch, for PRO and VIP
accounts only. With `Rules::simkl_rewatches` on, an update of something started
again with Rewatch goes out alone with `allow_rewatch=yes`. The answer's
`rewatch_status` says what came of it (an id also comes with a refusal), and
its `rewatch_id` goes with the next ones of that rewatch (`SimklRewatches`).
Not for an anime known by its series' ids: its seasons are titles of their own
on Simkl, which then goes on with the rewatch under way. Nothing else is ever
sent that way. A free account gets an answer without a status, so the plan is
asked for then, when the setting is switched on, and at a sign-in; on a free plan
the update goes out again without a rewatch and the setting goes off. A new
rewatch while an older one is under way needs nothing: Simkl closes that one
when an episode it has comes in again after 48 hours.

What wasn't watched in the player comes from `elsewhere`, with "Sync what
you watched elsewhere" on. Jellyfin has no feed of watched marks, so the app
keeps what was watched (by watched-state key, which outlives a replaced
file) and compares at start, on focus (on the iPhone: when the app comes to the
front), after a mark made here and every 10
minutes. The 50 newest and the count are enough when nothing was marked
here; otherwise it reads the whole list, in pages that overlap: when they
don't fit together, something changed meanwhile, and it reads them again. New items wait in the queue as unresolved entries, like an episode
finished offline.

- Code that changes watched marks holds `elsewhere::changing()` until it is
  done (`rewatch::until_exit` does). A look waits for that and 10 s more,
  and while a toast offers Undo, since the trackers have no undo.
  It also calls `elsewhere::marked` with the ids (`rewatch::marked` does).
- Nothing is compared while the player is open, or before Jellyfin has its
  last report. What was stopped there before "Count as watched at" doesn't
  count, even if Jellyfin calls it watched, unless it was played again
  after.
- A file added since the last look with an older play is no news: it was
  watched long ago and is only back.
- A rewatch whose last episodes were watched elsewhere stays for up to a day,
  until a look has found them and AniList can count it.
- Marking by hand keeps the date of an earlier play. A date from before the
  last look is replaced by the time it was noticed.
- As with the player, what is watched while a service's sign-in has expired
  waits for it.
- The first look only takes note. So does the one after the setting or
  the last service was turned off, or after a change of account.
- Items that vanish from the server are remembered, so a disk that was
  away doesn't send everything again.

Requests to the services are kept few (all limit them; AniList at
times to 30 a minute, and it counts each lookup in a query, so five rows
asked for together are five). `reuse::Reuse` keeps answers and lets callers that
ask at the same moment share one request:

- Details page: status, rating and next episode come from one AniList
  request per entry, kept 5 minutes or until the next episode airs. Simkl
  titles are kept until `/sync/activities` (asked at most every 2 minutes)
  says that kind of list changed, or 6 hours. Each rated list is fetched
  again only when its `rated_at` moved.
- When a season ends: for an anime the same AniList request also asks for the last
  episode on its schedule (`Coming` in `crates/trackers/src/anilist/airing.rs`). That
  only counts when its number is how many episodes there will be: until AniList knows
  that, a schedule often stops at 12. Its days are weekly ones until somebody enters a
  break, so it is only certain when the season's end date is the same day. For other
  shows `season_end.rs` reads Simkl's files for this month and the three after it (kept 6
  hours, shared with the Calendar), and takes the day from TMDB when Seerr is connected,
  so that it fits the next episode's.
- Lists screen: Simkl wants the lists read in full once, so they stay
  in the store with the activities they were read at, and a visit asks for
  the activities and what changed. They are read in full again after a week,
  since new episodes of a show don't count as a change. Disconnecting Simkl
  removes them.
- `kuragari_core::followed` is the one copy of the Watching, Planning and
  Rewatching lists, for Home, the details page and the Calendar (10
  minutes). The Calendar asks for four weeks at a time as you scroll, keeps
  what it loaded 15 minutes, and stops at the last date AniList has. The AniList
  screen reloads when its lists are over 5 minutes old. It also keeps Simkl's
  lists (10 minutes, or until a change is sent) and calendar files (3 hours),
  for Airing this week on Home.
- AniList's answers also outlast the app (`trackers::anilist::Shelf`, see
  below). Discover, anime pages and Lists show what was saved when AniList
  hasn't answered after 150 ms or can't, and the answer replaces it.
- A change the app sends updates or drops what is kept, and so does
  coming back to the window after opening a tracker's website. The Downloads
  clean-up asks again before it deletes. Refresh on Home and in Lists
  always asks.
- Watched updates that are due together share requests: Simkl gets up to 100
  in one, and AniList only the highest episode of each entry.
- Simkl's Discover reads files and title pages, which don't count towards the
  user's 500 requests a day; only Top rated does, with three. The rows are
  kept 6 hours. AniList's are looked at again after 30 minutes, and each is
  asked for only when its saved answer is too old.
- The searches in Browse and Search ask AniList or Simkl 500 ms after the last letter, and not at
  all when the text is back to what is on screen.
- After a 429 a client sends nothing until its `Retry-After` is over.

How long a saved AniList answer is good (`Kind::good_for` in
`crates/trackers/src/anilist/saved.rs`):

| Answer | Good for | Why |
|---|---|---|
| Your lists | 1 minute | They change on other devices. The screens keep them 5 minutes themselves |
| Next episodes of what you follow | 5 minutes, or until the next one airs | A new episode is what people look for |
| Page of an airing anime | 6 hours, or until the next episode airs | Score and episode count move |
| Page of one that isn't out yet, or ended in the last 3 months | 1 day | Dates and scores still move |
| Page of one that ended before that | 7 days | Hardly anything changes |
| Trending | 6 hours | Moves during the day |
| Season rows, Browse and search | 1 day | New titles are rare |
| All-time rows, recommendations | 7 days | Move over months |
| Calendar | 3 hours, past weeks 7 days | Air times shift, the past doesn't |
| Ratings of people you follow | 1 hour, or until you come back from the website | Theirs change without us knowing |
| AniList id of a MyAnimeList id | 30 days | Never changes once there |

- A page comes in one lookup, so its score, characters, staff and
  recommendations are as old as each other.
- Where a title stands on your list is kept apart from the answers and put into
  each of them, so a change made in the app shows everywhere at once. The
  standings are asked for again after 30 minutes, for all answers in one lookup,
  and after coming back from AniList's website.
- "Not on my list" searches aren't saved, since any change can alter them.
- Refresh asks AniList itself: for the lists and Discover on their screens, and for
  the episodes on Home and in the Calendar.
- Answers are saved per account, and signing out or a sign-in that has ended
  deletes them. They take up to 25 MB (`core/src/tracking/shelf.rs`); the oldest
  go first.

## The clients

- `MediaRef` (kind, title, year, ids, season, episode) is what the app
  hands to the trackers.
- `simkl`: the device sign-in (`PinFlow::start` / `poll`, AUTH V2), tokens
  that `Client` renews by itself, and `Client` for
  `/sync/history`, watched state and `/users/settings`.
  `page.rs` reads a title's public page (`title_page`) and finds a title by
  its TMDB id (`find_tmdb`, which reads where `/redirect` points without
  following it). `library.rs` reads the user's lists (`library`): in full the
  first time, then only what `/sync/activities` says moved. `entry.rs` reads
  which episodes are watched and saves one title's list, score, episodes,
  finish date and note, each with its own request. `browse.rs` reads the
  trending and calendar files on `data.simkl.in`, and Browse's and search's
  pages.
- `anilist`: sign-in with the implicit grant in the system browser. A
  loopback listener on `localhost:47621` serves the callback page, whose
  JavaScript posts the URL fragment back. A pasted token also works.
  `Client::set_progress` never lowers progress and never downgrades
  COMPLETED; REPEATING becomes COMPLETED with `repeat + 1`.
  `following` is where the people the viewer follows stand with one anime.
  `followed` is the watching, planning and rewatching lists with next
  episodes; `airing_schedule` gives the Calendar what airs in a period, and `airing_span` the first and last time there is.
- `mal`: MyAnimeList's API v2. Sign-in is OAuth with PKCE in the browser, without
  a secret, with a client ID that the user registers. Its address is
  `http://localhost:47621/mal-callback`, which MyAnimeList compares letter by
  letter. The refresh token is another one at each renewal, so it is saved each
  time. MyAnimeList answers 403 to whoever asks too much; the client then stays
  silent for a while.
- `anilist::Client::with_mal` (`anilist/mal.rs`) puts a MyAnimeList list behind
  AniList's client: the anime, their airing times and the catalogue come from
  AniList without an account, the list from MyAnimeList. Callers see AniList's
  types and ids either way. `MalIds` knows which id is which, from `animemap`
  first and then from AniList. An anime that AniList lacks gets an id of its own,
  1,000,000,000 plus MyAnimeList's. What MyAnimeList can't say (who you follow,
  a private entry) is left out.
- All clients map 429 (with `Retry-After`) and 5xx to retryable errors and
  other 4xx to permanent ones.

## Which entry an episode is

Joins two community lists, downloaded from raw.githubusercontent.com and
cached with ETag / Last-Modified revalidation. `tracking` checks them once a day,
also while the app runs, and announces `Change::AnimeLists` when one changed:

- Anime-Lists `anime-list-full.xml`: how each AniDB entry's episodes lie on
  TVDB / TMDB (default season, offset, per-episode and range mappings).
- Fribb `anime-list-mini.json`: AniDB id -> AniList id, plus movie ids, and which
  AniList id is which on MyAnimeList.

`Mapper::resolve_episode` tries, in order: explicit episode mappings, range
mappings, the entry's default season and offset, and absolute numbering.
AniDB episode numbers are used as AniList episode numbers.

An AniList id that Jellyfin gives an episode or a film wins over the lists.
One on the series names only its first entry, so there the lists win where
they count an episode anew, as when AniList splits the season in two
(`lists_or_series_id` in `crates/core/src/tracking/matching.rs`).

## Marking by hand

Which episodes a mark is about is in `kuragari_core::marking`. Marking and Undo are in
`marking::change`: on the server, for the rewatch, for the tracking services and for the
downloads. Both apps use it, each as its `Host`, and one change waits for the other
(`marking_turn`). While Undo is offered, `downloads::Hold` keeps the marks and any
clean-up from the show's downloads.
