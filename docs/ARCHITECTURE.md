# Kuragari architecture

How the app is put together: the crates, the app modules, the threading
model, where data lives and how the main flows work. For the visual design
see `DESIGN.md`; for what the app is for, see `PRODUCT.md`; for building and
running, see `DEVELOPMENT.md`.

## Licence rule

Kuragari is licensed under the GNU GPL, version 3 or later (`LICENSE`). Its
libraries and font keep their own licenses, listed in
`THIRD-PARTY-LICENSES.txt`. Run `scripts/licenses.sh` to write that list again
after `Cargo.lock` or the iPhone app's MPVUI changes and before a release. It
stops at a license that isn't approved in `scripts/licenses.toml`. The part on
the iPhone app's video player, `scripts/licenses-iphone-video.txt`, is written
by hand; the script stops when it is about another version of MPVUI.

Slint is used under GPL version 3. An app that isn't GPL, or one with extra
terms such as the App Store's, would have to use Slint under its royalty-free
license instead, which requires showing that the app uses Slint.

plezy (github.com/edde746/plezy) is GPL-3.0. **Do not read or translate its
code**, even though Kuragari is GPL too: the owner can only offer Kuragari
under other terms, such as on Apple's App Store, while all of its own code is
theirs. Build everything from public API documentation (Jellyfin OpenAPI,
Seerr/Overseerr API docs, Simkl API docs, AniList GraphQL docs, MyAnimeList API docs, the
community anime-list projects' READMEs).

## Layout

```
Cargo.toml              workspace root + the app crate (binary "kuragari")
build.rs                sets the Windows icon, adds libmpv search paths
src/                    the app: glue between the crates and the UI
src/bin/ui-preview.rs   every screen with mock data (no server, no mpv)
ui/                     Slint UI; ui/state.slint is the Rust <-> UI contract
crates/jellyfin/        Jellyfin HTTP API, websocket, SyncPlay, downloads
crates/seerr/           Seerr (Overseerr / Jellyseerr) API
crates/trackers/        Simkl, AniList and MyAnimeList clients and sign-in flows
crates/reach/           whether a service answers, as its client's requests tell
crates/animemap/        TVDB / TMDB / IMDb -> AniList id and episode mapping
crates/store/           SQLite store (settings, cache, tracker queue) + OS keychain
crates/netcost/         is this connection cellular, a hotspot or metered
crates/stills/          pictures of a video for the timeline, made with libmpv
crates/core/            what the desktop and iOS apps do alike (kuragari-core)
crates/ui/              compiles ui/*.slint, once for the app, its tests and ui-preview
crates/ffi/             the Rust side of the iOS app, called from Swift (kuragari-ffi)
scripts/dev-jellyfin.sh local Jellyfin in Docker with test media
ios/                    the iOS app (SwiftUI)
scripts/ios-rust.sh     builds crates/ffi for Xcode, with its Swift file
scripts/ios-test.sh     runs the iOS app's tests in a simulator
scripts/ios-ipa.sh      builds the iPhone app as an unsigned file, for Feather
scripts/ios-mpv-sources.py  packs the source code of the mpv in that file
scripts/ios-source.py   adds a released app file to ios/source.json
scripts/changelog.py    prints what CHANGELOG.md says about a version, for releases
ios/source.json         what Feather reads: the app and its versions
scripts/licenses.sh     writes THIRD-PARTY-LICENSES.txt
scripts/install-linux.sh installs or removes the newest release, for users
packaging/linux/        builds the Linux download, an AppImage with mpv inside
.github/workflows/      release.yml (manual runs only, workflow_dispatch)
```

The crates know nothing about Slint or, except `stills`, about mpv. The service crates don't know
each other either: the app passes data between them. Only `core` (on
`jellyfin`, `netcost` and `seerr`) and `ffi` (on `jellyfin`, `store` and `core`) build on others.
All service crates but `store` and `netcost`, which block, are async libraries that need a tokio
runtime supplied by the caller, take `&self`, are `Clone + Send + Sync`
(each wraps one `reqwest::Client`), and accept a base URL so tests can
point them at a wiremock server. No client ids or keys are built in: they
are constructor arguments.

## Crates

### jellyfin

- `Client::discover(address, DeviceInfo)` normalises what the user typed
  (tries `https://`, then `http://`, then `:8096`) and checks it is a
  Jellyfin server. `authenticate_by_name` returns a `Session`;
  `with_session` / `set_session` attach it. Clones share the session.
  Quick Connect is `quick_connect` (a code), `quick_connect_approved` (asks
  until it is approved) and `authenticate_with_quick_connect`. No sign-in
  request is redirected to another server.
- Browsing: `user_views`, `resume_items`, `next_up`, `latest`, `items`
  (`ItemsQuery` builder: paging, sort, filters, `Fields=`), `item`,
  `seasons`, `episodes`, `search`, people, collections, similar items.
  `ItemsQuery::premiered_between` narrows to a premiere window and
  `upcoming` reads `/Shows/Upcoming` (the Calendar).
- Playback (`playback.rs`): `playback_info` picks direct play, direct
  stream or a transcode and returns `PlaybackStart` (stream URL with
  `ApiKey`, play session id, external subtitles, media segments for intro
  / credits skipping, trickplay info). `report_start` / `report_progress`
  / `report_stopped` post to `/Sessions/Playing*`. Ticks are 10 000 000 per
  second; conversions clamp NaN and negative values.
- Websocket (`socket.rs`): `/socket` with the server's `ForceKeepAlive`
  handled inside `Socket::next`. `UserDataChanged` says what the user started,
  stopped or marked on any device, this one included: `Client::wrote_lately`
  tells its own changes apart (`written.rs`).
- SyncPlay (`syncplay.rs`): group requests are plain POSTs; commands and
  group updates arrive on the websocket with a server time (`When`).
  `TimeSync` estimates the clock offset from `/GetUtcTime` (lowest-RTT
  sample of the last 8).
- Downloads (`download.rs`): a streaming download that can resume with
  HTTP `Range`, and `update_user_data` to write offline progress back.
- Models (`models.rs`): every field is optional or defaulted, and unknown
  enum values map to `Unknown`, because servers omit fields, send `null`
  and add new item types over time.
- Chapters (`chapters.rs`): finds the intro, recap, credits and preview by
  chapter names, for the kinds the server has no segments for. The player
  waits for both the segments and the file's chapters
  (`Session::settle_segments`). A video the server converts has lost its
  chapters, so those come from the item.
- Whether the server answers (`crates/reach`), as every request tells:
  `Client::is_silent` for what can do without its answer, `is_gone` once it can't
  be reached. Clones share it.
- Errors (`error.rs`): typed (`NotSignedIn`, `Unauthorized`, `NotFound`,
  `Decode`, HTTP status, transport) with `is_transient()` for retry logic.

### stills

Pictures of a video for a timeline the server has none for. `Maker` opens the
video in a second, silent mpv of its own (`vo=null`), jumps to the keyframe
before the time asked for and takes a `screenshot-raw` at the picture's size.
It decodes on the CPU: for one picture that is quicker than starting up the
hardware decoder, and it makes no difference for 10-bit H.264. The video closes
after 20 seconds without a question. HDR is brought down to SDR in `hdr.rs`, as
the iPhone's mpv has no zimg to do it. In `crates/ffi` it is only there for iOS,
where mpv comes with MPVUI at link time (`crates/ffi/src/stills.rs`): on other
systems the Swift generator would need an mpv to run. Its own tests cover it.

### core

What both apps show or decide alike, so a fix reaches both: cards and hero
texts (`cards`), the user's own order of rows and which are off
(`arrange`), Home's rows and their usual order (`home`), casts and what else
someone is in (`people`), a film's collection (`collection`), trailers and extras (`bonus`), the Details texts (`details`), error sentences (`errors`),
library kinds and orders (`browse`), what plays next (`play`), when something
counts as watched and which position Jellyfin is told (`progress`), a title the
app was closed in near its end (`cut_short`), titles with
more than one file (`versions`), offline downloads (`downloads`), and which
failures can pass and how long to wait before asking again (`again`, see
[Asking again](#asking-again-what-a-page-couldnt-load)). How a title matches
what was typed, and how AniList's and Simkl's results become one list, is in
`title_search`. How a Japanese title is read, below it in Latin letters: AniList's
romaji, or converted if it is all in katakana, as nothing else can be converted
without guessing (`romanized`). For Seerr:
search results, where a title stands, seasons and qualities to pick, and the
requests waiting to be sent (`requests`), the list of all requests and what the
account may do with them (`request_list`), the seasons and requests of one title
(`request_window`), and the Trending, Popular and Coming
Soon rows (`discover`). `server_delete` words the question before something is deleted from
the server, and does it: through Seerr for a whole title that Radarr or Sonarr has,
else in Jellyfin, whose permission counts either way. No window,
settings or storage: the caller passes in what it has. The desktop turns
`CardData` into its Slint `Card` with `ToCard` (`src/library/cards.rs`).

`downloads` holds the list with its rules, trash and running tasks in one
`Downloads`, whose methods take its locks in order (running, rules, entries,
trash). An app loads and saves it (`parse_list`, `saved`), starts a task for each
download `start_next` returns, and implements `Host` for what a download needs of
it. A task calls `prepare`, `fetch` and `complete`, then `close` and `ended`.
Only `fetch` moves the video, so an app whose system does that in the background
can do its own from the `Fetch` that `prepare` returns. Its `url` has no token:
the request needs `Client::auth_header`. The paths on the list are absolute.
A transfer that outlived the app is taken up again with `adopt`. What the
downloads screens say and how they group is in `downloads/screen.rs`.

`tracking` is Simkl, AniList and MyAnimeList: sign-in (`signin.rs`, `keychain.rs`), turning
a finished item into queue entries (`matching.rs`, `scrobble.rs`), the queue
worker (`worker.rs`), ratings, Fix match and the status lines. `state.rs` holds
the clients they share. A status lookup answers with a `Stand` for each service
(`status.rs`), so that "didn't answer" and "isn't on a list" stay apart: a page
hands in the lines it shows, and one stays while its service is silent, if it is
about the same entry. A score that still waits to be sent shows in it. The app around it implements `Host` (`host.rs`): its
store, runtime and Jellyfin client, what Settings says, and `tell`, which gets
the news a screen may show. `match_fixes` keeps the matches corrected by hand:
per movie or season, the entry to use or "don't track". Everything that
resolves a title for a tracker asks there first. `matches` has the rules of
Fix match: what a title goes by now, where a season starts in a result, and
saving the choice. `elsewhere` finds what was watched without Kuragari's
player (see Tracking under Main flows); an app implements `Looks` for it. `rating_offer`
decides when a finished film or season is worth asking about. `reuse` keeps answers from the
trackers for a while, shared by callers that ask at once.

AniList's ids are the common key for anime, also on MyAnimeList. `anilist_client()`
is the client that reads: AniList's when it is connected, otherwise the one for
MyAnimeList. `anime_client(service)` is one service's own, for what changes
something. `EntryId::AniList` names an anime on both; on whose list it is edited
is a `Service` beside it (`edited_on`), and a card that means MyAnimeList's entry
starts with `mal:`.

`my_list` tells which entries of Simkl's and AniList's are the same anime (a
correction first, then the ids Simkl gives, one to one). Simkl often has a new
anime under its MyAnimeList id only, so AniList is asked for the other one:
for a single title when it is needed (`on_simkl`, `on_anilist`), and for the
lists once per anime (`name_all`, kept with the lists). It also holds the setting
that says where anime goes (`AnimeOn`: a switch per service, and whether a change
made by hand goes to all of them). `Rules::updating` and `leave_out_anime`
apply it, on top of the libraries that are switched off per service: neither
brings a service back that the other leaves out. When every service that is on
was signed out since, `AnimeOn::among` takes the connected ones. A title is anime when AniList
has it or Jellyfin's genres say so.

`lists` is what My list shows, which is called Lists in both apps. `fetch` loads one service's lists and matches
them to the library (`library`, `matching`: an anime season only where the show
has files of it). The seasons a show has files of tell that in one request for
the whole library. They don't where AniList's entries share a season (two parts
of one, or all seasons as one long one on TMDB) or where the server puts a show
together from several folders: `tell_episodes` reads the episodes of just those
shows, and `animemap`'s `Mapper::held` says which entries they are of. What
neither tells counts as there. `one_list` joins what both
services loaded (`merged`), and `words` has the sorting and what a card says.
Simkl's lists come without average scores: `scores` keeps them for 30 days and
says which to ask for next. Each app keeps what it loaded and draws from that,
so either service can fail or refresh alone.

`next_season` offers to request a show's next season near the end of the one
being watched. An app calls `look` once an episode is half over, so the answer
is there by its end, and `finished` when it was watched. `over_the_end` and
`on_the_page` are the two places that ask, each once; `answer` takes the answer.
The library may number seasons otherwise than Seerr, so the episode is found
there by the day it aired, and where that isn't certain nothing is asked. A
finished episode is kept in the store until its next season is settled: there is
none to request, it was answered with no, or Seerr has the request (the app says
so with `sent` or `not_sent`). So a question or request that is cut short by
closing the app, or by the server or Seerr being away, comes back with
`look_at_waiting`. A season that was declined, sent or undone is saved for the
account and never comes up again. One whose question was left without an answer
(`left_open`) comes once more, and the second time that is a no. Automatic still asks during a
rewatch and for a season that was deleted.

`season_of` says which season of a show on Seerr an entry is (`Of` in its
`Target`), for the ticks in the request sheet and for "Requested", which is only
for the seasons that were asked for. The anime lists come first
(`Mapper::tmdb_place`). For an entry they lack, the day it starts on AniList is
looked up among Seerr's episode dates, then the name is read ("Cour 2", "Season
2"). What isn't certain is `Unclear` and ticks nothing. `lists::seerr` finds the
show by the entry's own name, then without its season or part.

`discover_rows` names the rows of My list's Discover, says which there are with
the services in use, and puts them in the user's order: each app keeps the
`Arrangement` in its settings.

`settings_file` writes and reads the file of Export settings, for the settings
of any app that implements its `Settings` ([SETTINGS-FILE.md](SETTINGS-FILE.md)).
`news` says what there is to notify of and in which words (see Notifications
under Main flows).

`messages` names the groups of short messages that Settings can turn off. Give
one a `MessageGroup` only when it says that something went as it should. The desktop
app passes it to `App::toast_about`; `crates/ffi` hands it to Swift with the
message, and `Toasts.say` checks the switch.

### ffi

The Swift API of the iOS app, written with UniFFI. One `Kuragari` object
holds the database, the session and a small tokio runtime; `play` returns a
`Playback` that reports to Jellyfin. Everything comes back as finished text
and image addresses. An expired session signs out by itself and ends the call
in `SignedOut`. Swift's task cancellation doesn't reach Rust, so a screen
drops answers it no longer wants, and sign-in has `cancel_sign_in`. "Start
a rewatch?" is asked by Swift, between `play` and the player:
`Playback::rewatch_offer` says whether, and after a yes it calls `play` again.

`tracking.rs` is its `Host`. Swift passes a `TrackingListener`, which hears
from any thread. iOS may suspend the app right after a mark, so here a mark
(`Host::look_tells` is false in `marking::change`) queues what it changed itself, instead of leaving
that to the next look of `elsewhere`,
and notes them as finished here so that look passes over them. They wait 10
seconds (`on_marked`), since the services have no undo, and unmarking takes
back what isn't sent. `fix_match.rs` is one title's match on one service.
After something is finished, `offer_rating` tells the listener what to rate, and
`FinishedCard` asks. `next_season.rs` offers the next season to request, first
in a message like that of an Undo (`offer_next_season`, called by the player when the next
episode is announced), then to `FinishedCard` as well (`season_offered`).

`look_for_news` (`news.rs`) finds what to notify of. What was there before is
saved, since iOS starts the app anew for most looks. `transfer.rs` has the
phone's settings by the names the settings file gives them.

`downloads.rs` is the downloads' `Host`. iOS moves the videos: Swift passes
`Transfers` (start and stop one) and tells how they go (`transfers_found`,
`transfer_progress`, `transfer_ended`). Nothing starts before
`transfers_found`, or a video could be fetched twice. Two come at once while
the app is open. When it is left, `leave_downloads` hands iOS up to ten, since
the app may not run when one ends. The list is saved with paths inside the
Downloads folder, because iOS moves that folder with updates.

`downloads/shows.rs` has what a show is set to, by the core's rules. The `sync`
worker does the work: it queues episodes (`keep_up`), then deletes what was
watched (`clean_up`, `finish_shows`). `downloads/watching.rs` queues what the
Watching lists bring, and `downloads/finished.rs` keeps the shows to ask
about when neither service is connected; `FinishedCard` in `MainView` shows
the question. `Shelf::ask_shows` asks for a round, and
`shows_asked` waits for it. A clean-up deletes for good, so it leaves alone
what plays (`InPlay`), what was marked in the last 10 seconds (`Held`), and
everything while the shows' settings can't be read. The desktop app asks after
a rule is changed and can take it back; here `cleanup_question` asks before.

`server_delete.rs` keeps what was confirmed to be deleted from the server until its
Undo is over. When iOS is about to suspend the app, `finish_server_deletes` sends it.

`seerr.rs` is the `Host` of the Seerr connection (`kuragari_core::seerr_link`), and keeps the requests
that wait for their Undo, and the list of requests. When iOS is
about to suspend the app, `finish_seerr` sends what waits at once. A request
that Seerr doesn't take, or that can't reach it, is given up, and the app says
so with Try again; what fails while the app is away is said on its return.
Rows and search results come as Seerr gave them;
`Seerr::requested` says which titles were requested here since, and which seasons
("tv:1429/4") and entries of them, and the screens put that on top
(`ListCard::asked_as`).

`calendar.rs` keeps the weeks of the Calendar that are loaded. What there is on
a day comes from `kuragari_core::calendar`, which both apps share, along with
`anime_match` (which library title an AniList entry is) and `followed` (the
anime on the user's lists).

`player.rs` keeps the player's settings and gives mpv its options from them.
Which tracks a video starts with (`tracks`), what is skipped (`skips`), what
happens at such a part while it plays (`skipping`) and how subtitles look (`subtitles`) are in `core`, for both apps. Swift lists mpv's
tracks and chapters to `playback.rs`, which answers with what to pick
(`audio_pick`, `subtitle_pick`), the chapters and the parts to skip (`marks`).
`parts.rs` is "Parts to skip" for the season that plays, by the rules and in the
words of `core`'s `marks`; each change answers with what to skip from now on.
`skipping.rs` is `SkipRules`, one for each video in `PlayerModel`: the rules of
`core`'s `skipping` with the words for each part. `PlayerModel` tells it the
position (`follow`, and `look` straight after a jump), shows what it answers
and seeks where it says. Don't decide in Swift what is skipped or offered.
Parts skipped in one go are one offer: `Skipping::offered` has all of them, and
the `Segment` that `SkipRules` hands to Swift then has the words and the end of
the whole run.
`libraries.rs` finds out which library something is in (`core`'s
`item_library`, kept in the store for offline), for the languages set per
library. mpv gets those with `Playback::options` just before the video opens,
as the player is made before the server has answered.

`PlayerSource` and `SubtitleFile` addresses carry the access token: never log them.

### ios

The iOS app: SwiftUI on `crates/ffi`, with video by MPVUI (libmpv in a view).
Run `scripts/ios-rust.sh` on a Mac, then open `ios/Kuragari.xcodeproj`. It
writes the library and its Swift file into the package `ios/KuragariKit`; git
ignores both, so run it again after changing Rust code. Your signing team
goes in `ios/Config/Local.xcconfig`. `AppModel` holds who is signed in and
opens the player, and `PlayerModel` is one playback. `Sitting` holds what goes
on to the next episode (speed, zoom, sleep timer), and `NowPlaying` is the
lock screen. While the app isn't on screen iOS decodes no pictures, so a video
started from the lock screen plays without its video track until the app is
back. The exception is picture in picture, which iOS opens by itself when the
app is left while a video plays (unless Settings say no), or the player's menu. It doesn't say when it won't, so
`PlayerModel.left` waits up to half a second for the window before it pauses.
Whether the video may play is decided in `PlayGate`: a sheet, a finger on the
timeline, a call, the sleep timer, leaving the app and a group each stop it and let
it go on by its rules. `PlayerModel` tells it what happened and does what it answers,
so a new reason to pause goes in there, with a test in `PlayGateTests`, which needs no
video. Every change of the position by a jump goes through `PlayerModel.jump`.
The pages are in
`Browse/`; they load again when `AppModel.changes` goes up. Whatever a page asks
for goes through a `Loading` (`Shared/Loading.swift`), one for each part that can
fail by itself. It drops an answer that nobody waits for any more (asked for again
meanwhile, cancelled, another account, or the page wants something else), says what
went wrong, opens the sign-in when that has expired, and has pictures that failed
tried again. The page only says what it asks for and what it does with the answer.
What `Loading.missed` says loads again by itself with `.keepsTrying`
(`Shared/KeepsTrying.swift`). Not through it: Home's rows from Seerr, Search's
sections of AniList and Simkl, and Fix match, which each keep part of an answer. `TrackingModel` hears
from the tracking services, `SeerrModel` from Seerr. Simkl's and AniList's client IDs are built in from
`KURAGARI_SIMKL_CLIENT_ID` and `KURAGARI_ANILIST_CLIENT_ID`, set when
`ios-rust.sh` runs; without them the user enters their own, as always for MyAnimeList. My list is in `Lists/`,
beside the library in its tab: `MyListModel` loads it and reads the page to
show, and `EntryModel` is one title in the list editor. A debug build
started with `-demo` (or `-demo worst`, `empty`, `offline`, `slow`) shows
made-up titles and downloads without a server; `-demo-code` and `-demo-own` with it show the
steps of signing in to the services, the second also Seerr's. `-demo-offer` asks for a rating, `-demo-season` for the next season, and with
`-demo-downloads` the downloads move on (`Demo/`, a file for each area). Xcode's previews
(`PagePreviews`) show single screens with it. Swift
only overrides in a class, so each area is a subclass of the one before it, and
what several of them need is in `DemoBase`. The demo has no Rust object behind
it, and a function it doesn't override would crash the app: a test in
`crates/ffi/src/tests/demo.rs` finds those.

A running download tells how far it is about twice a second, which would draw
every page that shows a download again, and close menus that are open. So Rust
tells steps (`progressed`) apart from changes (`changed`), and
`DownloadsModel` reads both off the main thread. `page` changes with the latter
only. How far one is now is in `mark`, `now` and `summary`: read them in a small
view of its own, never where a menu is made.

Screens show a change once they are told of it, so whatever changes something
they show tells them at once, and not after the server has answered: that can
take most of a minute. When the server has something else than the pages may
show (offline progress arrived, something was watched on another device), Rust
calls `server_moved` and the pages load again. So they do when the app was away
(see [Changes from other devices](#changes-from-other-devices)).

`Downloads/BackgroundTransfers.swift` has two background sessions, one of them
not over cellular: what iOS keeps of a stopped transfer holds that rule, so
changing the setting needs the other. iOS never has more than "Downloads at the
same time" allows, also once the app is left: over HTTP/2 it ignores a session's
limit and loads all it has. The next ones start when iOS wakes the app, after
all it had have arrived. iOS can start the app without a screen to report a
transfer, also while the iPhone is locked. Until it was unlocked after a restart
the sign-in can't be read, so `AppModel.start` then only starts the downloads. What is needed to go on
with a stopped transfer is kept where its `.part` file would be.

What is handed to a background session while the app isn't on screen is
discretionary: iOS may hold it until the iPhone charges on Wi-Fi. So on iOS 26
`Downloads/WaitingDownloads.swift` asks for a `BGContinuedProcessingTask` once
the user has asked for downloads and some have to wait. It keeps the app awake,
and what starts in the background meanwhile uses two sessions of the app's own,
which iOS doesn't hold back but which end with the app. When iOS or the user ends
that task, and when the app is opened again, those transfers move to the
background sessions with what they have; a conversion can't, so it starts over
when the task ends. Opened again, it stays where it is. iOS doesn't say whether
the user or iOS itself ended the task, so that never pauses or deletes a
download. It doesn't begin without a tap, so auto-downloads alone don't start it.

iOS can also accept the request and drop it without an error. That happens when
the task's name doesn't begin with the bundle ID the app runs under, as after
signing it with another one, and was reported when an update adds a name to
`BGTaskSchedulerPermittedIdentifiers`: iOS may keep the older version's list.
So `WaitingDownloads` looks 10 seconds later whether it began or is in line, and
the Downloads settings say if not (`DownloadsModel.heldBack`).

`Shared/BackgroundLook.swift` asks iOS for a background app refresh while a
show auto-downloads, downloads are still to come, notifications of new
episodes or requests are on, or something watched offline is still to be sent
(`progress_waits`). iOS decides when that comes, and gives about 30 seconds:
enough to ask the server and hand it the transfers. Transfers begun in the
background are discretionary, so iOS may hold them until the iPhone charges on
Wi-Fi. `AutoDownloadsView` tells the user all of this.
`Shared/Notifications.swift` shows what the look found, and opens the title when
a notification is tapped.

`PagesAhead` (`Shared/PagesAhead.swift`) has title pages there before they are
opened: on Wi-Fi those of Home's banner and of the first cards of its wide rows, and
everywhere those that were open before. What it keeps is only good until
`AppModel.changes` or the account changes or Home loads again, and the page still asks the server
as it opens. Only Jellyfin is asked ahead, not Simkl and AniList, which limit
requests; `Details.may_stand` tells the page whether to keep a place for their
answer. A view asks ahead with `.loadsPagesAhead`.

Home itself shows as it was last (`Kuragari::last_home`) until the server has
answered. Without a connection it starts with the downloads instead
(`firstHome`), so `AppModel` hears from iOS how the iPhone is connected before
any page shows: Home would change to them while it is still coming in. A few
seconds later, on Wi-Fi, `.loadsTabsAhead` has the first posters of the library
that was open last, the calendar and the user's lists loaded.

`AppModel.look` has the accent colour, card size and "Hide spoilers".
`Theme.accent` and what goes with it are read from there, so never keep one of
them in a constant. `AppModel.hides` says whether a title or a picture has to
wait until its episode is started.

Without the server the pages fall back on `crates/ffi/src/downloads/offline.rs`,
which makes Home's rows, search results and what a title's page tells from the
downloads alone. A film's or episode's details are saved with its download; a
show's are kept apart (`downloads.shows`, the rules in
`kuragari_core::downloads::series`, shared with the desktop) and asked for when
an episode is added or, for older downloads, once the server is there. Loading
the show's page renews them. Pages ask `serverIsAway` first, so they don't wait
for a server that was away just now. `playsWithoutServer` is stricter, for a tap on
Play: it also counts a server that is only silent so far (see Playback). An error counts as "away" without a
connection and for a proxy's own answers (502 to 504, 520 to 530), not for a 500.
While a download plays, `downloadedNeighbours` says at once which downloaded
episode is next, and `neighbours` corrects that once the server has answered.

### seerr

`Client::new(base_url, api_key)`; `me()` validates the key. `search` (results
decoded one by one, so a person result can't break a page), movie and TV
details with per-season status, `request_movie` and `request_tv(Seasons)`,
each with an optional `Quality`, `quality_choices` (the profiles of the
Radarr or Sonarr that gets requests),
collections, `requests` (newest first, declined dropped; the Calendar),
`request_list` (every request, page by page, with who asked and how far its
download is), `approve`, `decline`, `retry` and `delete_request`,
and `poster_url` for the TMDB image CDN. The key is sent as an
`X-Api-Key` header marked sensitive, never in a URL. 403s for quota and
missing permission are told apart.

### trackers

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

### animemap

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

### store

One SQLite database in WAL mode. The API is synchronous and each call is one
short transaction; clones share one connection behind a mutex. Migrations
run in `IMMEDIATE` transactions keyed on `user_version`, and a database from
a newer build is refused with a clear error.

Both apps open it through `kuragari_core::saved`, which goes on when the file
is damaged (`rescue`):

- Every start checks the file (`PRAGMA quick_check`). Once a day `copy_daily`
  copies a sound one to `<file>.copy`, without the cache. A sign-in makes a
  new copy at once: the token in the keychain is of the last account.
- A damaged one is kept as `<file>.damaged`, and a new file takes its place in
  one step. What can still be read whole is taken from the damaged file, table
  by table. Most of the file is cache, so usually nothing else is lost and the
  user isn't told.
- Settings that can't be read come from the copy, or are gone without one. The
  user is told either way (`saved::notice`), also when the app stops before it
  can say so. What was only true when the copy was made is taken out
  (`saved::without_the_outdated`), or it would be done twice: updates for the
  trackers and offline progress that waited, what was watched at
  the last look, episodes to ask Seerr for a next season about, and deletes waiting on an Undo. A new list of things to send or
  delete later belongs there too.
- Files of downloads that the older list doesn't have stay on the disk.
- When it can't be repaired, on a full disk for example, the app still starts if
  its settings can be read.
- Only damage counts. A database from a newer build or a file that can't be
  opened (an iPhone that is still locked) is left as it is.

- `settings`: JSON values by key (`get` / `set` / `delete`). The parts to skip
  that someone set for a show are under `show-marks.<series id>`, by season
  (`crates/core/src/marks.rs`). They come before the server's marks, which come
  before chapter names; another source would go between those two. Parts of
  the user's own are `SegmentKind::Own` with a number, kept with their name and
  what to do in `SeasonMarks::own`, so ask `SeasonMarks` and not `Skips` what
  happens at a part and what it's called.
- `cache`: small response cache with expiry.
- `queue`: pending tracker updates. `enqueue(service, dedupe_key, payload)`
  checks the dedupe key against recent history (24 h) in the same
  transaction; `due(now, limit)`, `mark_done` (moves the row to history),
  `mark_failed` (exponential backoff, at most 6 h).
- `secrets`: tokens and keys in the OS keychain (Windows Credential
  Manager, macOS Keychain, Secret Service on Linux), service name `kuragari`
  (entries from the old name `rfin` are still read, and deleted on sign-out).
  On iOS it is `kuragari.after-unlock`: those can be read while the iPhone is
  locked, once it was unlocked after a restart. Entries under `kuragari` move
  there when they are read.
  When no keychain can be reached the app may choose an in-memory store
  and tells the user. Secrets are never written to a file.

## App modules (`src/`)

| Module | What it does |
|---|---|
| `main.rs` | Start-up: paths, store, device id, tokio runtime, window, module `init`s; shutdown. |
| `app.rs` | `App`: the shared context (window handle, runtime, store, Jellyfin client, paths, navigation, toasts). `App::spawn` runs work on tokio and a completion on the UI thread; `App::spawn_change` is the same for a change someone made, which quitting waits for. |
| `again.rs` | Loads what a page missed by itself while the page is open (see [Asking again](#asking-again-what-a-page-couldnt-load)). |
| `log_file.rs` | The log: what goes to the terminal also goes to a file, with crashes and without tokens or logins in addresses. The file itself is `kuragari_core::log_file`; the iPhone app's log is `crates/ffi/src/shared_log.rs`, which keeps only Kuragari's own lines. |
| `old_name.rs` | Brings over settings and the image cache from when the app was called rfin. |
| `library.rs`, `library/` | Jellyfin sign-in (`account.rs`), Home (`home.rs`), library grids (`grid.rs`, their posters in `posters.rs`, going to a letter or the end in `jump.rs`), details pages (`details.rs`), what Home leads to before it is opened (`ahead.rs`), Home as it was last for the next start (`last_home.rs`), search (`search.rs`), going back and opening items (`navigation.rs`). `cards.rs` turns items into cards; `errors.rs` words what goes wrong. |
| `extras.rs` | The details page sections that load after the page: quality badges, "Ends at", tracker status, cast and crew, the people you follow on AniList, collection, More like this, the Details panel, Seerr's missing seasons. A reload keeps the More like this titles, because the server picks new ones each time it is asked. The tracker status is asked again once the queue worker has sent something (`trackers_changed`). |
| `bonus.rs` | The Trailer button and the row Extras of a title's page, on `kuragari_core::bonus`: a trailer that is a file plays, a link opens the browser. An extra is a card of kind `extra`, which has no page and only plays. |
| `play_options.rs` | The player's settings menu (zoom, sleep timer, sync, audio output, shaders, file info, performance overlay, ambient light) and its Up next list; UI in `ui/player-menus.slint`. |
| `player.rs`, `player/` | mpv set-up and control. `playback.rs` starts and stops an item and reports progress, `poll.rs` follows mpv, `tracks.rs` has the track menus and choices remembered per show, `stream_audio.rs` switches the audio of a video the server converts, `subtitle_files.rs` adds the subtitle files, `segments.rs` shows and carries out what `core`'s `skipping` decides about intros and credits (what is skipped, "Go back", and when the up-next card comes over the credits or the last seconds), `parts.rs` the parts someone set themselves ("Parts to skip"), `rebuffer.rs` how much loads before playback goes on after it ran dry (1 s after a start or a jump, else 5 s), `landing.rs` keeps the seek bar at the spot picked until mpv gets there, `watch.rs` follows mpv and sends seeks without the UI thread ever waiting for it, `jump.rs` is the one way to another spot, for the user, the player itself and a Watch Together group (exact, or by keyframes while a key is held or the bar is dragged), `frame.rs` steps by one frame while paused, `up_next.rs`, `trickplay.rs`. |
| `video.rs` | mpv's OpenGL render context drawing into a texture that Slint shows as an image (double-buffered; GL state saved and restored). |
| `now_playing.rs` | The OS's "now playing" controls and media keys: MPRIS on Linux, the system media session on Windows and macOS. `player.rs` publishes what plays after each poll; buttons come back as a `Command`. |
| `keys.rs` | Keys by their place (`[`, `]` and `/`, in the player also `,` and `.`, on layouts that type something else there), what the layout has on them (Wayland's keymap or X11's; other systems show the US ones), and Alt+U / Alt+O as Page Up / Page Down. Sees keys before Slint, through the window hook in `mouse.rs`. |
| `quit.rs` | The closing steps after the window (last report, saves that wait): once, after the event loop, or on macOS when ⌘Q, the Dock or logging out ends the app from inside it. |
| `ring.rs` | Where the arrow keys, Page Up / Page Down and Home / End take the ring over a page's posters, for every page that has one. A page gives its grids and rows, top to bottom (`RingGrid`), and holds where the ring is (`RingSpot`); `ui/ring.slint` has the calls. What the first arrow key does, and what is above the first row, stays the page's own. |
| `awake.rs` | Keeps the screen on while something plays (`wants_screen` in `player/poll.rs` decides). Linux: the screen saver service over D-Bus, and Wayland's idle inhibitor or X11's screen saver suspend. Windows: `SetThreadExecutionState`. macOS: an `NSProcessInfo` activity. |
| `next_season.rs` | The offer to request a show's next season, on the Up next card and then on a card of its own (`ui/next-season-card.slint`). When and for what is `kuragari_core::next_season`'s work. |
| `notify.rs` | System notifications: new episodes of shows you've started, Seerr requests that arrived, finished downloads, new versions. D-Bus on Linux, toasts on Windows, Notification Center on macOS; a toast in the app when the system takes none. A click opens the title. |
| `updates.rs` | New versions of Kuragari: what GitHub's newest release is, when to ask and whether the user was told. |
| `toasts.rs`, `toast_rows.rs` | Which toasts are up and in what order, how long each stays, which are about the same thing, and that an Undo offer is either undone or carried out, once. Without a window or a clock; `app.rs` tells it how much time went by, and `toast_rows.rs` brings the window's rows in line. The iPhone's own is `ios/Kuragari/Shared/Toast.swift`. |
| `prefs.rs` | Settings: one JSON value, mirrored in the Slint `Prefs` global, turned into mpv options (only changed options are re-applied). Every change goes through `commit` or `apply`; `effects` lists what a change sets off in the rest of the app. `prefs/transfer.rs` exports and imports them as a file ([SETTINGS-FILE.md](SETTINGS-FILE.md)); a setting that only fits one computer goes in its `THIS_COMPUTER`. |
| `tracking.rs` | Tracking (`crates/core`) in the desktop app: its `Host`, and the sign-in cards in Settings. |
| `elsewhere.rs` | What was marked watched by hand or watched in another Jellyfin app: the desktop side of `crates/core/src/elsewhere.rs`. |
| `matches.rs` | The Fix match sheet and refreshing the page after a correction (rules in `crates/core/src/matches.rs`). Corrections (`match_fixes.rs`) are kept by library id; a film's follows it to a new id once the old one is gone from its server. |
| `rewatch.rs` | The Rewatch button, and whether to ask "Start a rewatch?" (`offer_at`; the player asks, see Playback). What is being watched again, marking it unwatched and putting it back is in `kuragari_core::rewatch`, shared with the iPhone app (`crates/ffi/src/rewatch.rs`): each app gives it its settings and downloads as its `Host`. |
| `versions.rs` | Titles with more than one file: which version plays and downloads (the rules both apps share are in `kuragari_core::versions`), the pick kept per movie or show, and the Version menu. `settle` turns whichever version the server listed into the title, with the chosen file first in `media_sources`. |
| `watched.rs` | Marking a season, a whole series or everything up to an episode watched or unwatched, with an Undo that restores each episode. Which episodes that is, is in `kuragari_core::marking`. Marking and Undo, for one title too (`card_menu.rs`, `library/details.rs`), are in `kuragari_core::marking::change`: on the server, for the rewatch, for Simkl and AniList and for the downloads. Both apps use it, each as its `Host`, and one change waits for the other (`marking_turn`). What offers Undo is each app's own. While Undo is offered, `downloads::Hold` keeps the marks and any cleanup from the show's downloads. The show is on a saved list, from which the sync worker (`take_marks`) then tells them. |
| `request_list.rs` | The Requests tab in Downloads: Seerr's requests with their titles and status, and answering, retrying or deleting them as far as the account may. Shows `kuragari_core::request_list`. `count` asks how many wait for this account's answer, for the rail: after each load or change, and with each look for news (`notify.rs`). |
| `requests.rs` | The `Host` of the Seerr connection, request results in search, the request sheet (seasons, quality). What they say comes from `kuragari_core::requests`. Connecting, saving the sign-in, checking it at every start and forgetting it are in `kuragari_core::seerr_link`, the same in both apps: each hears of a change through `Host::seerr_changed`. A request that Seerr doesn't take, or that can't reach it, is given up: the cards go back, and a toast says so with Try again. Nothing is kept to be sent later (older versions did; `saved::open` drops what they left). `seerr_link::follow` notices when it goes away and when it is back (see [When a service can't be reached](#when-a-service-cant-be-reached)). |
| `server_delete.rs` | The Delete from server sheet, and the Undo that has to be over before anything is sent. What goes, its words and through which server are in `kuragari_core::server_delete`. |
| `person.rs` | A cast member's page: their titles in the library, and through Seerr their roles and the titles to request. Who is in a cast, finding someone on Seerr and the cards are in `kuragari_core::people`, shared with the iPhone app. |
| `everywhere.rs` | What became known of a title (requested, on another list, another score), told to every place that shows it. A new place that keeps titles is added here. |
| `title_menu.rs` | The rows under the line in the sliders menu of a title's page, and the services behind its Open in |
| `titles.rs` | The page of a title the library lacks, opened from a Seerr cover: on AniList (handed to `lists/page.rs`), from Simkl's catalog, or with Seerr's details. Which comes first follows where My list shows anime from (`lists::anime_on`). |
| `hop.rs` | An anime's entry on the other service, for the link and the status on its page, and AniList's page for a title of Simkl's: a correction first, then the ids the services have for each other, then the closest entry. |
| `search_choices.rs` | The list in Settings that orders the sections of Search, with AniList and Simkl apart or together, on `kuragari_core::search_sections`. |
| `discover_choices.rs`, `row_choices.rs` | The list in Settings that orders and hides the rows of My list's Discover, and what it shares with the one for Home's rows (`home_rows.rs`). |
| `lists.rs`, `lists/` | My list, the one screen for AniList and Simkl, on `kuragari_core::lists`: showing the user's lists (`lists.rs`), what each service loaded and the screen's menu (`service.rs`), Simkl's lists (`simkl.rs`) and the average scores on Simkl's covers (`scores.rs`, one request per title, kept 30 days). The list editor (`entry.rs`, with Simkl's side in `entry/simkl.rs`) reads one entry fresh and sends only the fields that changed; what a form means on each service is in `kuragari_core::list_entry`, and reading an entry and the words for how a save went are in `kuragari_core::lists::editor`. The iPhone app has no window of its own rules around the editor, so its steps from opening to saving are in `editor/session.rs` there, with `crates/ffi/src/list_editor.rs` on top. `mine.rs` joins what both services loaded when it is drawn, so either can fail or refresh alone. An anime on several services has one editor (`entry/both.rs`): the form is AniList's, or MyAnimeList's without it, `kuragari_core::list_entry::both` says what of a change goes to the others, and their parts are sent after the form's own is through or waits. MyAnimeList is not a third column beside AniList: `Service::AniList` in `src/lists` means the anime lists, whoever has them. Discover (`discover.rs`) and Browse (`browse.rs`) serve both, each with its own state. What Discover's rows are and how they are read is in `kuragari_core::lists::discover`, what a catalogue can be asked in `lists::catalogue`, and putting a title on Planning in `lists::planning`, all shared with the iPhone app. `search.rs` fills Search's sections of AniList and Simkl, one for each or one for both (`AppState.finds`, a search of its own per section): it asks the services when the typing pauses, and leaves out what is on the user's lists or, above it, to request, but not what the library has, since a wrong match would hide it; the rules are in `kuragari_core::title_search` and `kuragari_core::lists` (`found.rs`, `search.rs`). `shelf.rs` is the row "On your lists" in the app's Search, from what is loaded of the lists. AniList's alone: the page of an anime the library lacks (`page.rs`); what such a page says is worded in `kuragari_core::lists::about`, and which part of a show that AniList splits it opens at is in `lists::parts`. The iPhone app's page for a title that the library lacks reads all of it in one go with `kuragari_core::lists::title_page`, with `crates/ffi/src/discover/page.rs` on top. `picks.rs` holds the cards they share, so a request or a save shows everywhere at once; what a card is and how it is matched to the library is in `kuragari_core::lists::picks`. The iPhone app has the same in `crates/ffi/src/discover.rs`, with catalogues and the search under it: what is known of a title is kept once there (`Finds`), and each page follows it. The order of Search's sections is in `crates/ffi/src/search_sections.rs`, and a list editor that changes one service says where the anime stands on the other (`stand_of` in `editor/session.rs`). |
| `calendar.rs` | The Calendar's screen: an endless scroll of weeks, and a month grid. What there is comes from `kuragari_core::calendar`. `calendar/timeline.rs` keeps the loaded weeks, their places and what to load next, without the UI (ui-preview uses it too); `calendar/show.rs` puts them on screen. |
| `downloads.rs`, `downloads/` | Offline downloads, on top of `kuragari_core::downloads`: loading and saving the list (`list.rs`), starting and stopping (`queue.rs`, `run.rs`), the workers and toasts for space, connection and server (`space.rs`, `cellular.rs`, `server.rs`), the Downloads screen (`screen.rs`, `groups.rs`, `menu.rs`, `show_page.rs`; `actions.rs` has the right-click menu and select mode; `show_page.rs` is the Downloaded side of a series' details page: which side a show was last on, its season and episodes), deleting with Undo (`trash.rs`), offline playback (`offline.rs`) and syncing offline progress back (`sync.rs`). `shows.rs` and `cleanup.rs` keep synced shows filled and delete what was watched; `watching.rs` auto-downloads the Watching lists of AniList and Simkl. |
| `download_info.rs` | The details page of a downloaded show without the server: the series (facts, description, cast, trackers) is kept with its downloads and brought up to date each time the page loads. Opened from Downloads the page shows this at once, and the server's answer completes it. |
| `download_search.rs` | Search while the server can't be reached: matches finished downloads by title (accents and punctuation ignored) and builds their cards. |
| `syncplay.rs` | Watch Together: the sheet, and what a group makes mpv do. The rules are in `kuragari_core::together`. |
| `favourites.rs` | The heart: Jellyfin's favourites, shown at once and taken back on failure, one request per title at a time; what Home's Favourites row asks for. |
| `item_library.rs` | Which library a show or movie is in (rules and store in `crates/core/src/item_library.rs`; asked when it plays or downloads, kept for offline), for the languages set per library. |
| `images.rs` | Poster / backdrop loading with a disk cache and a small in-memory cache. |

### Long grids

Slint draws, lays out and hit-tests every element that exists, on screen or
not. `PosterGrid`, `CardRow` and `EpisodeGrid` therefore keep one empty cell
per item and build the card in it only near the screen (`RowsInView` in
`ui/components.slint`). Elsewhere the cell holds an `OffscreenItem`, a bare
label and action, so screen readers still find every item. Cards the keyboard can reach from elsewhere stay
built too. State that must outlast scrolling away belongs on the cell, not
the card. To measure: `PREVIEW_ITEMS=2000 PREVIEW_BENCH=8000 ui-preview library`
in a release build.

`opacity` between 0 and 1 draws the whole element into one texture first, and
graphics cards refuse one taller than about 16,384 pixels (8,192 points at
2x). It fails without an error: letters go missing for good, or the grid is
black. So anything that can grow long fades with `LongFade`
(`ui/components.slint`), which draws only what is on screen, or on the
`SmoothScroll` around it, never with its own `opacity`. To check: run
`ui-preview` with `PREVIEW_ITEMS` and `MESA_DEBUG=context` on Linux and look
for `glTexImage2D(invalid`.

The library grid also lets go of posters far from the view and loads them
again before it gets back there (`src/library/posters.rs`), so memory doesn't
grow with the library.

There is one grid for all libraries. When another library opens, the one that
was open is set aside with its cards and its place, without posters (`LEFT` in
`src/library/grid.rs`). It is asked for again when it shows next if it was read
more than 5 minutes ago or something changed since (`LibraryState::behind`).

## Threading model

- **UI thread.** The Slint event loop runs on the main thread. mpv is also
  only touched there, and so is all group state in `syncplay.rs` and all
  player state in `player.rs`. Slint types (`Image`, models) are only
  created on this thread.
- **One tokio runtime.** `main` builds a multi-thread runtime with two
  worker threads. All network work runs there. Library code never starts its
  own runtime and there is no `block_on` anywhere.
- **Crossing over.** UI handlers call `App::spawn(future, completion)`: the
  future runs on tokio and returns plain `Send` data; the completion runs
  on the UI thread (through `slint::invoke_from_event_loop`) with the
  window, and builds the Slint values there. Images are decoded on a
  blocking thread into a `SharedPixelBuffer` (which is `Send`) and become a
  `slint::Image` on the UI thread.
- **Blocking calls.** Keychain access always goes through
  `spawn_blocking` (it can show an unlock prompt). SQLite calls are short
  and run where they are needed, including on the UI thread.
- **Locks.** Only `std::sync::Mutex` is used. Its guard is `!Send`, so the
  compiler stops a guard from being held across `.await` in a spawned task.
- **Shutdown.** When the window closes, `main` gives the runtime two seconds
  (`shutdown_timeout`) to finish in-flight work, such as the final
  "stopped" report.

### Stale results: generation counters

Every screen that loads data asynchronously keeps a generation counter
(`library.rs` `GEN`, `extras.rs` `GEN` / `FRIENDS_GEN`, `titles.rs` `GEN`, `person.rs` `GEN` /
`SEERR_GEN`, `request_list.rs` `GEN`,
`seerr_link.rs` in `kuragari_core` for the connection, `requests.rs`
`SEARCH_GEN` / `SHEET_GEN`, `player.rs` `PLAY_GEN`, `syncplay.rs`
`GROUP_GEN`). A new request bumps the counter and captures the value; the
completion drops its result if the counter has moved on. This is how a
slow answer for a page the user already left, an older search, or a
previous connect / disconnect never overwrites newer state. New async UI
code should follow the same pattern.

### When a service can't be reached

Jellyfin, Seerr and the tracking services are followed in one way, in both apps
(`kuragari_core::away`):

- Each client notes in its `reach::Reach` how its requests end. No answer
  counts as away, and so does a proxy that answers for the service (502 to 504
  and Cloudflare's 520 to 530, `reach::is_away_status`). Each error type says
  so with `is_away()`: use that, never a match on the transport error.
- `away::gone` waits until a request failed, and asks the service itself
  before it counts as away: one slow page is no outage. While all is well,
  nothing extra is asked.
- `away::back` asks again after the pauses of [Asking again](#asking-again-what-a-page-couldnt-load),
  and at once when the window or app is in front again or the iPhone has
  another connection, or when the service answered something else meanwhile,
  such as a page that loaded again. A signal that comes while it is asking isn't lost
  (`away::Checks`).
- `away::gone_from` is `gone` for a client that can change while it waits,
  after another sign-in.
- The sentences are `away::server_away`, `service_away` and `label`.

Who follows: `downloads/server.rs` for Jellyfin (each app has its own, as the
downloads wait for the server too), `kuragari_core::seerr_link`
for Seerr, `kuragari_core::tracking` for Simkl and AniList (`News::Away`). When
one is back, everything that waits is asked for at once: `again::hurry` on the
desktop, `ReachModel.returns` on the iPhone. Only a service that had too many
requests keeps its pause. `crates/ffi/src/reach.rs` tells Swift which of the
four are away.

### Asking again: what a page couldn't load

A load of a page doesn't fail for good because a service is busy or away.
`kuragari_core::again` has the rule for both apps:

- An error `Passes` if asking later can help: a 429, a 5xx, no connection. A
  rejected sign-in or a title that doesn't exist can't.
- A load runs inside `noting`, which returns what it missed besides its
  answer. Code that logs a failure and goes on without that part calls `note`
  with the error beside the log line, however deep it is. `tokio::spawn` and
  `JoinSet` tasks aren't heard: give them a `noting` of their own and pass the
  result on with `keep`.
- `Again::pause` is the wait the service asked for, or else a pause that
  doubles: up to a minute for Jellyfin and Seerr, 10 minutes for AniList and
  Simkl. `said` puts "Kuragari keeps trying." into the message.

On the desktop each load is a `Part` in `src/again.rs`. It calls `begin` when
it starts and `settle` when its answer is on the page, with a closure that
loads it again. That runs only while the page the load was for is on screen
and the window isn't hidden, and one part at a time. `begin` returns true when
the load started by itself: it then shows no spinner, empties nothing and
raises no toast. The Calendar's marks and a page's matches to the library have
parts of their own, so only those are read again.

## Where data lives

Paths come from `directories::ProjectDirs` for `kuragari`
(`~/.local/share/kuragari` and `~/.cache/kuragari` on Linux; the platform
equivalents elsewhere). If there is no database there yet, `old_name.rs`
copies the one from when the app was called rfin.

| What | Where |
|---|---|
| Settings, caches, tracker queue | `<data dir>/kuragari.sqlite3` |
| The database's daily copy, and the last damaged one | `kuragari.sqlite3.copy` and `kuragari.sqlite3.damaged` beside it |
| Log, with crashes | `<data dir>/logs/kuragari.log`, and `kuragari.old.log` for the part before (2 MB each) |
| Preferences | settings key `prefs` (one JSON value) |
| Download list | settings key `downloads` (one JSON value; each entry keeps its Jellyfin item) |
| Series of downloaded episodes | settings key `downloads.shows` (Jellyfin series items by id; fetched again if lost) |
| Library shows on the AniList Watching list | settings key `downloads.watching` (while that auto-downloads) |
| The same for MyAnimeList's and Simkl's | settings keys `downloads.watching_mal`, `downloads.watching_simkl` |
| Episodes set back to unwatched, for auto-download | settings keys `set_back.<user id>.<series id>` (also what was watched at the last check), `set_back.marks.<user id>` |
| Their seasons on the lists, to go on after one that is finished | settings key `downloads.watching_seasons` |
| Jellyfin server and account | settings keys `jellyfin.last_server`, `jellyfin.account` |
| Seerr address, tracker client ids | settings keys `seerr.url`, `simkl.client_id`, `anilist.client_id`, `mal.client_id` |
| Corrected tracker matches | settings key `tracker.matches` (one JSON value, by Jellyfin item id and season) |
| What was watched at the last look, and what was played here since | settings keys `elsewhere.known`, `elsewhere.here`, `elsewhere.looked` |
| Simkl lists as last read | settings key `simkl_library` (one JSON value, with whose they are) |
| Average scores of Simkl's titles | settings key `simkl_scores` (one JSON value, by title, with the day read) |
| A library's filters on the iPhone | settings key `library.filters.<id>`; what they ask the server for is `kuragari_core::browse::Picks`, which the desktop's grid uses too |
| AniList's answers | the store's cache, keys `anilist:...`, by account |
| Home as last loaded, shown at the next start (up to 14 days old) | the store's cache, key `home.last.<server id>:<user id>`; gone after signing out |
| My list's filters on the iPhone | settings key `my_list.filters` |
| Volume, track choices per show | settings keys `player.volume`, `tracks.<series id>` |
| Version picked for a movie or show | settings keys `version.<series or movie id>` (a movie: under the id of each version) |
| Library of a show or movie | settings keys `library.<series or movie id>` |
| Install id sent to Jellyfin | settings key `device_id` |
| Tokens and keys | OS keychain, service `kuragari` (iOS: `kuragari.after-unlock`): `jellyfin.token`, `simkl.token`, `anilist.token`, `mal.token`, `seerr.api_key` |
| Image cache | `<cache dir>/images` (files named by SHA-256 of the URL, written to a temp file and renamed). The iPhone app has a `URLCache` instead. Neither keeps a picture over 150 days: TMDB allows six months at most |
| Anime lists | `<cache dir>/anime-lists` |
| Downloaded media | `Kuragari` in the videos folder (`rfin` if that is already there), or the folder set in Settings |

Downloaded files are laid out like a Jellyfin library:

```
Movies/<Title (Year)>/<Title (Year)>.<ext>
Shows/<Series>/Season 01/<Series> - S01E02 - <Episode>.<ext>
Shows/<Series>/Specials/...
```

The server's pictures for the timeline are in `<file>.trickplay` beside the
video. The list doesn't mention that folder. While they are fetched it is called
`<file>.trickplay.part`.

Every name goes through `sanitize()`, which removes path separators,
control characters and leading / trailing dots and avoids Windows reserved
names, so a title from the server can't leave the download folder.

## Main flows

### Playback

1. `player::play` asks Jellyfin for `playback_info` (or uses the local file
   of a finished download) and bumps `PLAY_GEN`.
   A title with several files goes through `versions::settle` first. Jellyfin
   (12 at least) treats each version as an item with its own id, resume point
   and markers, and lists the one watched last in Continue Watching and Next Up,
   so an id from there may be a version's. Reports carry the title's id and
   the version's media source id. A resume point carries over between
   versions of the same length (within 10 s). A title counts as
   watched while any version is. `/UserPlayedItems` marks them all;
   `/UserItems/{id}/UserData`, which keeps play counts and dates, changes only
   the one, so `Client::unwatch` goes on to the others. A Watch Together group plays the version
   that stands for the title.
   Opened from a page at the first episode of a season of a finished show, it
   asks "Start a rewatch?" (`rewatch::offer` in core): `ask_or_begin` holds
   what would play until the answer. After a yes the episode is asked for once
   more, as it is unwatched by then. A downloaded episode 1 gets its watched mark
   and resume point from the server first (`local_offer`), for at most 1 s, and 2 s
   with the question. The iPhone asks for every download, for as long. Neither waits
   while the server is silent (`Client::is_silent`: a request failed or has waited
   for 2 s, and nothing was answered since; a failure counts for a minute). It may only
   be slow, though. So where the server might name another episode or version than the
   downloaded one, the iPhone waits up to 5 s, unless it is gone (`is_gone`). Going on from another episode, trying
   again and Watch Together never ask.
2. A video the server converts has one audio track and no subtitles, so both
   apps ask for it through `play.rs` in the core: with the subtitles inside it
   as files (`stream_options`), and a second time if the audio should be another
   (`settle_stream`). Picking another one asks again (`with_audio`): the desktop
   goes on with the same session in the new stream (`stream_audio.rs`), the
   iPhone opens the video again (`Playback::with_audio`). Such a stream comes
   in pieces of a few seconds, so mpv has to read from before the spot to land
   on it (`reads_before`).
3. mpv loads the stream URL; external subtitles are added with `sub-add`
   (http and https addresses only). mpv fetches each file before it answers,
   and the server may take minutes to get one out of a large video, so nothing
   on the UI thread waits for it (`subtitle_files.rs`). Once all are there the
   remembered one is picked, unless someone picked another meanwhile.
   Resume position, preferred tracks, speed and the "rewind when resuming"
   setting are applied once the file is loaded. That setting also counts when
   playing on after a pause (`playback::play_on`), the whole way each time,
   but not back out of or into the credits, nor if it hasn't played since it
   was last moved (`Session::starts_here`). The track languages come
   from the item's library where Settings gives it its own
   (`prefs::library_options`), otherwise from the settings for everything; a
   track remembered for the show wins over both. It is matched by language and
   title, then by whether it is forced or a file, then by its place among
   tracks alike. mpv can't tell that a subtitle file is forced, so that comes
   from Jellyfin's stream list, which a download keeps.
4. Every 10 s, and on pause / seek, a progress report goes to Jellyfin from
   tokio. A downloaded file also updates its download entry.
   Jellyfin marks an item played by itself past 90 %, so until ours counts
   it as watched the reported position is held just below that
   (`reported_position`); the stop sends the real resume point.
5. At the end (or on stop past the "count as watched" mark: the start of the
   credits where the server or a chapter name marks them, else a percentage) `finish` sends
   the stopped report (retried with backoff), marks the item played, hands
   it to `tracking::on_finished` and starts the up-next countdown.
   If the app goes away past that mark without closing the player (a crash,
   swiped away, ended by iOS), what plays is still in the store
   (`cut_short`), and it counts as watched at the next start, by the owner's choice:
   for Jellyfin through the offline progress, for Simkl and AniList through
   `tracking::finished_at` with the time it was left. Going back before the
   mark or closing the player removes it.

### Tracking (Simkl, AniList and MyAnimeList)

1. `tracking::on_finished` resolves what each connected service needs:
   Simkl gets a `MediaRef` built from the item and its series' provider
   ids; AniList and MyAnimeList get an AniList media id and episode from
   `animemap`, which MyAnimeList's client turns into its own. A match
   corrected by hand (`match_fixes`) replaces either; saving one matches
   waiting updates again and lets sent ones be sent again on a rewatch.
2. One queue entry per service goes into the store with a dedupe key, so
   stopping at the credits and later finishing the same episode scrobbles once.
3. A single worker task drains due entries whenever something is enqueued,
   otherwise it sleeps until the next retry (at most 15 minutes). 401 keeps
   the entry until the user signs in again, 429 pauses that service, other
   retryable errors back off. An update still to be matched also waits: for a
   new Jellyfin sign-in, for the account it was watched with (30 days), and for
   a tracker that was signed out, while the other one gets its part.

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
here; otherwise it reads the whole list. New items wait in the queue as
unresolved entries, like an episode finished offline.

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
- As with the player, a service whose sign-in has expired isn't sent what
  is watched meanwhile while the other one is connected.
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
  below). Discover, anime pages and My list show what was saved when AniList
  hasn't answered after 150 ms or can't, and the answer replaces it.
- A change the app sends updates or drops what is kept, and so does
  coming back to the window after opening a tracker's website. The Downloads
  clean-up asks again before it deletes. Refresh on Home and on My list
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

### Downloads

- The list is held in memory and saved to the settings key `downloads`.
  1 to 4 downloads run at once (Settings, default 2); the rest wait.
- Data is written to `<name>.part`, fsynced and renamed when complete. An
  original-quality download resumes with `Range` after a pause, a network
  error or a restart; a transcode starts again.
- A download that breaks off because of the server (unreachable, 429, 5xx,
  401, stalled) goes back to the queue, and `server_watcher` asks
  `/Users/Me`. While there is no answer nothing starts, the app shows as
  offline and the check repeats (5 s doubling to 60 s, or at once when a page
  loads again); then everything carries on. If the server is fine, only that
  download waits (1, 5, 15, then 60 minutes; getting further starts the
  count again) and then fails. Other errors (can't write, not allowed, item gone)
  fail at once and wait for Try again.
  A pause between two tries ends when the download is stopped, so Resume
  doesn't wait for it.
- Posters and backdrops are written to a `.part` file too. One that is empty,
  left by a full disk, counts as missing (`has_picture`) and is fetched again:
  with the title's next download or at the next start (`Downloads::fill_art`).
- A finished download whose file is gone counts as failed until the file is
  back (`Downloads::look_for_files`). The disk is asked without the list
  locked, as a drive may be slow to answer. While the folders of all shows
  and movies are away too, the drive isn't connected, and its files still count
  towards the space limit (`Entry::away`).
- Without the server both apps take Continue Watching from `downloads::go_on`.
  Specials are listed first but come last there and for Play (`next_of`).
- The space limit (Settings, off by default) counts finished files, part
  files, deletes still waiting on Undo and the whole expected size of
  running downloads. `plan` starts only what fits; the rest stays queued
  and shows as "no-space". The size is asked from the server before a file is
  written (`admit`), and again every 15 minutes while it waits. Nothing is
  deleted to make room.
- A full disk works the same way. `look_at_disk` asks for the free space every
  minute and before a download is written, and `Downloads::room` gives the
  lower of the limit and what fits on the disk with 0.5 GB left free
  (`KEPT_FREE`). One that fills the disk goes back to the queue
  (`RunError::DiskFull`), and fails after three times in a row without getting
  further (`Entry::full`). A used-up quota fails at once where the system says
  so, as nothing tells how much of it is left. On the iPhone Swift gives the free space, as iOS makes room by
  itself for what the user asked for.
- Auto-download is a number per show (`download_rules`), or for the whole
  Watching list on AniList, MyAnimeList or Simkl (`downloads/watching.rs`, three
  switches, off by default): the next few episodes of each show, up to a total of
  unwatched ones for all of them. It reads `kuragari_core::followed`, so it adds next to no AniList requests, places each
  episode in its AniList entry (corrected matches first) to download only the
  seasons on the list, and shares the total out one episode per show at a time.
  With "Continue with next season" (on by default) the season after those follows
  once they run out, within the same numbers. AniList takes a finished season off
  the list, and the next goes on it only with its first episode watched. In between
  the season is known from an earlier check with the same accounts (`Seasons`,
  `with_left`), and counts only if AniList has it as Completed. Nor does a next
  season follow that is Completed, Dropped or Paused there. Both are asked for in
  one request each (`followed::standings`), kept for 10 minutes; without an answer
  nothing new is added and nothing goes. While the server lacks episodes of the
  season on the list, the next one waits. A season that is missing isn't skipped,
  and one that is a series of its own in the library isn't found: nothing there
  says it follows.
  `downloads/lists.rs` in the core reads the lists for both apps and makes one of
  a show that is on several, so nothing downloads or counts twice. When a service
  doesn't answer, its shows stay as they are and the other's go on. Simkl has an
  anime by season, like AniList, and it is placed by its AniList id, or by a match
  corrected on Simkl alone; where the user
  is with the next one is on its lists already. A TV show is one entry there with
  all its seasons (`Whole`). Which of its episodes were watched is asked for up
  to 100 shows in one request (`simkl_episodes`), and again only once more of a show
  was watched there. An anime without an AniList id
  goes on only in the season Jellyfin has something watched of.
  A show's own number wins and doesn't count, also one that follows
  Settings (`as_in_settings`, kept up to date by `follow_settings`); `left_out` keeps a show out.
  Both only queue episodes: the space limit decides what starts.
- An episode set back to unwatched is downloaded again although a later one is
  watched, or AniList or Simkl still has it as watched, as a mark as unwatched
  isn't sent there (`set_back`). Marks made in Kuragari are noted as they are made. For
  those from another app, each check of a show remembers what the server had as watched and
  when it was played (`kuragari_core::set_back`). One that isn't watched any more was
  set back, unless its date is newer: Jellyfin calls an episode unwatched as soon as it
  is started again. So the first check only remembers, and what was watched and set back
  elsewhere between two checks isn't noticed, nor within ten minutes of watching:
  a mark as watched could still be undone. Up to the show's number of these come on top of the next
  ones. If later episodes of the show fill the Watching lists' total, the earlier
  one goes over it until some are watched: nothing on disk is deleted for it.
- Clean-ups take only what was seen since it was downloaded (`Entry::seen`),
  and a finished show only once all its downloads are, queued ones included.
  A download that plays (`Downloads::plays`) stays until it is over.
  A changed rule that would delete something waits for an answer; Cancel takes
  back every change not answered yet.
- A download takes the picked version, asked for by that version's id:
  `/Items/{id}/Download` ignores `mediaSourceId`. Once begun it keeps its version. With
  another one picked, it plays only without the server.
- After a mark by hand the downloads of that show or film are held
  (`downloads::hold`) until Undo is over, so no clean-up takes them before.
- Quality is the show's own (`download_rules`) or Settings', read when a
  download starts.
- A conversion holds one audio track (`Host::audio`). The other preferred
  languages come after the video, each as a file `<name>.a<index>.mka` beside it
  (`downloads/more_audio.rs`), in the slots that videos leave free. The download
  is done and plays without them. Jellyfin's `/Audio` addresses always send a
  video's first track, so `Client::more_audio_url` asks for a small video
  (not under what graphics cards encode) with one picture a second. The list notes which are missing when the download
  starts, so older downloads and languages added later get none. On the iPhone
  iOS moves them like the videos, under an id with `#` in it.
- Jellyfin names a conversion after the file, the device and `playSessionId`. With
  the same three it sends the last one again, whatever track or quality is asked
  for, so each kind of conversion has a `playSessionId` of its own.
- With "Don't download over cellular" on, a watcher asks `netcost` every
  5 seconds how the computer is online. On cellular, running downloads go
  back to the queue; nothing starts until another connection is up. If the
  system can't tell, downloads run and Settings says so.
- Progress made while watching a download is kept on the entry and marked
  `pending_sync`. While the server answers, the player's own reports carry
  it and clear the flag. Otherwise a sync pass sends it with
  `update_user_data` once the server is back, and clears the flag only if
  nothing changed since. The further place wins (`downloads/places.rs`): the
  entry keeps what the server had when that progress was begun (`begun_from`), and if the
  server's place has moved since, to one further than here, or the title was finished
  there, it stays and a message offers the place from here. The iPhone saves what it is to
  offer (`Shelf::unshown`) until that was on screen, as iOS may end the app before. While the server's hasn't
  moved, any place from here is sent, so starting over counts. Reports of an open player
  hold back under the same rule (`may_report`), asked when none got through for a minute.
  That a title is watched is sent only when it is news, so a mark taken away on another
  device stays away.
  When the server shows a later play on another device,
  its place stays, and only that the title was watched is sent. Any answer but
  "ok" counts as the server being away unless `/System/Info/Public` answers: a
  proxy in front of it may say 404 meanwhile. A title the server fails at by
  itself (a 500) waits for the next pass and holds up no other. Closing the player shows the new
  place at once (`note_stopped`), and the icon for progress that waits after
  `UNSENT_AFTER` without an answer, though the report may still arrive.
- A mark made by hand while the server is away is kept too (`Downloads::keep_mark`,
  settings key `marks.waiting`) and changes the downloads at once.
  `marking::later::send` sends the marks in their order before the progress, as
  what is watched after a mark counts after it. While one waits, a new mark waits
  behind it even if the server answers. A mark isn't sent while its Undo is offered,
  and its show counts as held until then, so nothing is deleted or
  overwritten. A title played on another device later than the mark is left as it
  is, and one that is right already isn't sent, so it isn't counted twice. A
  first play gets the date of the mark. Marks aren't sent as progress, since
  most are of titles without a download, and only the server knows what a season
  has. What the server refuses of a mark goes back to how the server has it. A
  show isn't started over while a mark of it waits (`later::none_left`): sent
  afterwards, it would end the rewatch. Favourites aren't kept. Pages load again
  after a mark, but not while the server is away. So the iPhone app lays
  `Downloads::marks_waiting` over what they show (`AppModel.marked`); the desktop
  changes its cards itself.
- Where a stream stopped goes the same way (`Downloads::keep_streamed`), noted
  before the last report leaves. A title without a download gets an entry that
  is `removed` from the start, so no screen shows it, and that goes once the
  server has the progress. If the title is another account's download, it is
  kept aside in `Downloads::others`, as the list has one entry per title. Until
  it is sent, the title resumes from there (`with_unsent`).
- Home shows it too, while the server doesn't answer: both apps keep the titles
  as the server last sent them (`home::OnHome`), also for the next start, and
  put on the cards what `with_unsent` changes about them. So a later place from
  another device stays, as on a load. Nothing is ever put back from there: once
  the server has it, the next load brings its cards. A title seen to its end
  leaves Continue Watching and Next Up. What comes after it only the server knows.
- An entry holds one account's progress, that of who downloaded it. Whoever
  else is signed in sees the download as not watched (`in_order`, which every
  screen lists from): where they are themselves only the server knows. The
  entry isn't changed. Signed out, everything shows as its owner left it.
- What became of the files on the server is looked up every 15 minutes, before
  auto-download, and when a title's page opens on the desktop
  (`core/src/downloads/newer.rs`). Jellyfin makes an item's id from the file's
  path. Replaced under its old name, a file keeps the id and gets another size,
  the only thing compared: dates change when nothing else did. Under a new
  name it is a new item, found by provider ids or name and year, an episode by
  its number. The download then takes the new id (`old_ids` keeps the earlier
  ones), so its page knows it, it isn't downloaded twice, and offline progress has
  a place to go. Progress whose title isn't there at all waits (`unplaced`).
- `prepare` saves the server's pictures for the timeline with the download
  (`core/src/downloads/previews.rs`). If they can't be had, the download goes on
  without. `fill_previews` gets them later, with the look for newer files every 15
  minutes: for downloads from before, and for those the server hadn't made
  pictures of yet, as is usual for an episode that was auto-downloaded. A title the
  server had none for is asked about again after six hours.
  `trickplay::Previews` in the core picks where a player's pictures come from. A
  download has them saved, or `stills` makes them; it asks the server only when
  neither works.
  A stream takes the server's; if there are none, `stills` makes them only of the
  original file and not over cellular, as each picture loads a few MB.
- A newer file is only a hint (`Entry::newer`). "Download again" deletes the old
  file first and queues the entry again with its progress. The old file isn't kept until the new
  one is here, as one entry has one file, and both would count towards the
  space limit. If the new one doesn't fit under that limit, nothing happens, nor while
  downloads wait for Wi-Fi or the server doesn't answer: it is asked right before.
- "Auto-download newer files" (`auto_newer`, off by default) does the same unasked, at
  the end of each sync round (`Downloads::replace_next`). One at a time, and only with a free
  slot, a connection that may download and the server there: each title doesn't
  play offline until its new file is here. The server is asked about it once more just
  before, and a file that changed in the last five minutes waits, as it may still be
  copied. `Entry::replacing` marks that one, so
  if it fails or is paused, the others keep their files. Watched ones, those left in the
  middle of another cut or downloaded in another quality, and any that play or have an Undo open keep the hint.

### Notifications

- What is new and its wording are in `crates/core/src/news.rs`, for both apps.
  The points below on when to ask are the desktop app's; the iPhone app asks when
  iOS wakes it (see ios).
- One task in `notify.rs` asks Jellyfin for its newest episodes and Seerr
  for the API key user's requests, every 5 minutes. Neither Simkl nor AniList
  is asked. The first check after a start (or a switch turned on, or another
  account) only looks, at every episode there is, so what came while Kuragari
  was closed isn't announced.
- An episode counts as new by show, season and number, so a better copy of
  one that was there is not. It is announced when any episode of its show is
  watched or started.
- A request has arrived when Seerr marks it completed or its movie available.
  Seerr versions that don't mark requests as completed are asked for the
  requested seasons, at most every 30 minutes.
- `downloads.rs` announces a movie when it finishes and a show when none of its
  episodes are waiting or running any more. Episodes held back (by the space
  limit or cellular, or for another account) don't count as waiting. `notify.rs`
  leaves it out while Kuragari's window has the focus, also during a video, and it
  doesn't come later. The other notifications come either way.
- `updates.rs` asks GitHub's API for the newest release at most once a day (and
  again after an hour while there is no answer), only with "New versions" on.
  Each version is announced once; Settings > General shows it until it
  is installed. Drafts and releases marked as pre-release aren't offered, nor a
  version such as 0.5.0-beta.1 to who runs a finished one. Versions compare as in
  Semantic Versioning, so a release tag has to be `v` and the version in
  `Cargo.toml`, which `scripts/changelog.py` checks before the build. Settings key `updates`.
- On Linux only a release with a file ending in `-linux-x86_64.AppImage` counts.
  GitHub's "latest" release has to be one: publish a release for the iPhone alone
  with `--latest=false`, or it hides the newest one for Linux. A tag such as
  `v0.5.0-beta.1` becomes a pre-release (`release.yml`), so nobody hears of it, and
  who runs a beta hears of the finished version.
- A click only raises the window while a sheet is open, and opens Downloads
  instead of a downloaded title when offline.

### Updating Kuragari

- `updates::Copy` says how the running Kuragari was installed. An AppImage in a
  folder of the user's updates itself. Anything under `/usr`, `/opt` and the
  like (not `/usr/local`, nor an AppImage in `/opt` that is a user's file)
  belongs to a package manager: it isn't told of new versions at all, so the app
  never gets in the way of a package. Every other copy gets a link to the
  download page.
- Update asks GitHub again, downloads the AppImage into the folder of the old one
  (`.kuragari-update.part`), and checks its size and the SHA-256 that GitHub's API
  gives for it. A release without one is only offered as a download. The checksum
  comes from GitHub too: it catches damage, not a stolen GitHub account.
- The new file is renamed over the old one, so its path, and with it the menu
  entry, stays. The running version keeps the old file open and goes on.
- Restart closes Kuragari in the usual way, then `main` becomes the new version
  (`exec`). The files that the AppImage hands to the program inside are closed
  first, or the old version would stay mounted.
- `scripts/install-linux.sh` installs the newest release to
  `~/.local/bin/kuragari`, with a menu entry, and stops when a package has
  installed Kuragari.

### Changes from other devices

- Both apps keep the websocket open while signed in
  (`kuragari_core::together::line::keep`). When Jellyfin says that something was
  started, stopped or marked elsewhere, `Host::changed_elsewhere` loads the page
  on screen again and has the downloads ask for their places. Changes made here
  come back too, and are left out for 3 seconds.
- Jellyfin says nothing of a pause, nor of how far a video that plays is. So the
  page also loads again when the desktop's window comes to the front (at most
  once a minute), and on the iPhone when the app was away for 20 seconds.
- After a lost connection anything may have changed, so the page loads again.
- While the player is open nothing loads: closing it does that anyway.
- Without a connection at all, as behind a proxy that lets no websocket through,
  it is tried again at most every 5 minutes, and at once for Watch Together.
- `crates/core/tests/changes_live.rs` tests it with two devices on a real server.

### Watch Together (SyncPlay)

- While in a group, the player asks `syncplay` first: play, pause and seek
  become requests to the server, and the server's commands (each with a
  `When` time) drive mpv for every member.
- Before playing, each member reports Buffering, then Ready once the file
  is loaded, so the group waits for slow members.
- Small drift is corrected with playback speed, large drift with a seek.
- The websocket stays open while signed in and reconnects with backoff
  (1 s doubling to 30 s, see [Changes from other
  devices](#changes-from-other-devices)). The server takes a member with a lost connection
  out of the group, so the app joins it again.
- Both apps share this. `kuragari_core::together::Group` holds the state and
  has no clock, network or player of its own: it takes what the server or the
  player says and returns what to do (`Act`) and what to tell the server
  (`Report`). `together::line` has the websocket, the clock and the order of
  requests, for an app that implements `line::Host`: `App` in `syncplay.rs`,
  `Inner` in `crates/ffi/src/together.rs`.
- On the iPhone the app may be left at any time. It then steps out
  (`Group::step_out`): the group stops waiting for it, and catches it up once
  it is back (`step_in`). After the player was closed, "Watch" in the sheet
  opens the group's title again (`Group::watch`).

## Conventions

- Dates and times go through `core`'s `dates`: what the clock says here, the
  days between two dates, and reading the servers' texts. It uses jiff, because
  chrono is no longer maintained (RUSTSEC-2026-0543). Slint still brings chrono
  along for the desktop app. Air dates are days of the calendar, so no time zone
  applies to them.
- Edition 2024. No `unwrap()` / `expect()` on network or user data.
- One `thiserror` `Error` enum per crate. The app uses `anyhow` where it only
  passes an error on, and turns errors into short toasts and logs the
  details. A function whose `Err` is the finished sentence for the user
  returns `Result<_, String>`.
- A module too big for one file is a folder of submodules by topic. Its own
  file keeps the shared types and `init` and re-exports the rest, so callers
  write `downloads::sanitize`, not `downloads::files::sanitize`. Items start
  private and get `pub(super)` only when a sibling needs them.
- Don't drop a `Result` with `let _ =` when its failure could explain a bug
  report: `app::log_failure`, or `player::try_set` / `try_command` for mpv.
- Never log tokens, or URLs that carry `ApiKey` or a login. A server address
  can have one for a proxy (`https://user:password@host`), and so does every URL
  built from it.
- UI state and callbacks live in globals in `ui/state.slint` (`AppState`,
  `Prefs`, `SyncPlay`, ...), so screens don't need prop drilling. Every
  callback declared there has a Rust handler.
- New UI follows `DESIGN.md` and uses the tokens in `ui/theme.slint`;
  durations come from the theme so Reduce motion applies everywhere.
- Builds on GitHub run only when started by hand.

## Testing

- `cargo test --workspace`: unit tests and wiremock tests for every crate.
  The app crate's own tests need libmpv installed to link.
  Slint turns the screens into more than 80 MB of Rust, so compiling
  `crates/ui` takes about 8.5 GB of memory; everything else stays below 2 GB.
  Don't add `--lib`: it compiles the screens a second time, for tests they
  don't have.
- `crates/core/src/downloads/clash_tests.rs` runs downloads through random
  steps in random order (start, pause, delete, Undo, watch, clean up) and
  checks after each one what must always hold. A normal run tries a few
  hundred orders. After changing how downloads start, stop, are deleted or
  are watched, try more:
  `PROPTEST_CASES=200000 cargo test --release -p kuragari-core clash`.
- `scripts/ios-test.sh`, on a Mac: the iOS app's own tests (`ios/KuragariTests`),
  in a simulator it makes for them. They are about what only Swift does
  (`PlayerModel`, `DownloadsModel`, `BackgroundTransfers`, `AppModel`); what is
  in `crates/ffi` or below is tested in Rust. They run inside the app, which then
  shows an empty window instead of signing in (`Start` in `KuragariApp.swift`).
  `FakeServer` is the demo with the answers a test is about, so a test that calls
  something new of `Kuragari` or `Playback` has to answer it there: without an
  answer it would reach Rust, which isn't there, and crash. The player's tests play
  `minute.mkv` with the real mpv. Staying signed in over an update of the app
  isn't tested: install the old build in a simulator, sign in, and install the
  new one over it.
- `scripts/dev-jellyfin.sh` starts a local Jellyfin with test media;
  `JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p jellyfin --test live`
  (and `--test syncplay_live`, and `changes_live` and `offline_live` of
  `kuragari-core`) run against it. Without the variable these tests skip
  themselves.
- `cargo run --bin ui-preview -- <screen>` renders a screen with mock data
  for screenshots and design review.
