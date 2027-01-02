# The iPhone app

Code: `crates/ffi/`, `ios/`

SwiftUI in `ios/` on the Rust code in `crates/ffi`.

## The Swift API (`crates/ffi`)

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

`certificates.rs` passes on the question whether to trust a server. Signing in ends in
`KuragariError::Untrusted` with it, and `Seerr::asks` has it for Seerr. `TrustListener` hears
when a server in use has another certificate (`TrustModel`).

`calendar.rs` keeps the weeks of the Calendar that are loaded. What there is on
a day comes from `kuragari_core::calendar`, which both apps share, along with
`anime_match` (which library title an AniList entry is) and `followed` (the
anime on the user's lists).

`player.rs` keeps the player's settings and gives mpv its options from them.
Which tracks a video starts with (`tracks`), what is skipped (`skips`), what
happens at such a part while it plays (`skipping`) and how subtitles look (`subtitles`) are in `core`, for both apps. Swift lists mpv's
tracks and chapters to `playback.rs`, which answers with what to pick
(`audio_pick`, `subtitle_pick`, `subtitles_for`), the chapters and the parts to skip (`marks`).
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

## The app (`ios/`)

The iOS app: SwiftUI on `crates/ffi`, with video by MPVUI (libmpv in a view), which comes from
[our copy of it](https://github.com/everybodydies/kuragari-player) with a newer FFmpeg. Run
`scripts/ios-rust.sh` on a Mac, then open `ios/Kuragari.xcodeproj`. It writes the library
and its Swift file into the package `ios/KuragariKit`; git ignores both, so run it again
after changing Rust code. Your signing team goes in `ios/Config/Local.xcconfig`.
`AppModel` holds who is signed in and opens the player, and `PlayerModel` is one playback.
`Sitting` holds what goes on to the next episode (speed, zoom, sleep timer), and
`NowPlaying` is the lock screen. While the app isn't on screen iOS decodes no pictures, so
a video started from the lock screen plays without its video track until the app is back.
The exception is picture in picture, which iOS opens by itself when the app is left while
a video plays (unless Settings say no), or the player's menu. It doesn't say when it
won't, so `PlayerModel.left` waits up to half a second for the window before it pauses.
Whether the video may play is decided in `PlayGate`: a sheet, a finger on the timeline, a
call, the sleep timer, leaving the app and a group each stop it and let it go on by its
rules. `PlayerModel` tells it what happened and does what it answers, so a new reason to
pause goes in there, with a test in `PlayGateTests`, which needs no video. Every change of
the position by a jump goes through `PlayerModel.jump`. The pages are in `Browse/`; they
load again when `AppModel.changes` goes up. Whatever a page asks for goes through a
`Loading` (`Shared/Loading.swift`), one for each part that can fail by itself. It drops an
answer that nobody waits for any more (asked for again meanwhile, cancelled, another
account, or the page wants something else), says what went wrong, opens the sign-in when
that has expired, and has pictures that failed tried again. The page only says what it
asks for and what it does with the answer. What `Loading.missed` says loads again by
itself with `.keepsTrying` (`Shared/KeepsTrying.swift`). Not through it: Home's rows from
Seerr, Search's sections of AniList and Simkl, and Fix match, which each keep part of an
answer. `TrackingModel` hears from the tracking services, `SeerrModel` from Seerr. Simkl's
and AniList's client IDs are built in from `KURAGARI_SIMKL_CLIENT_ID` and
`KURAGARI_ANILIST_CLIENT_ID`, set when `ios-rust.sh` runs; without them the user enters
their own, as always for MyAnimeList. The user's lists are in `Lists/`, beside the library
in its tab: `MyListModel` loads it and reads the page to show, and `EntryModel` is one
title in the list editor. A debug build started with `-demo` (or `-demo worst`, `empty`,
`offline`, `slow`) shows made-up titles and downloads without a server; `-demo-code` and
`-demo-own` with it show the steps of signing in to the services, the second also Seerr's.
`-demo-offer` asks for a rating, `-demo-sending` is about to send what was watched while signed
out, `-demo-season` for the next season, and with
`-demo-downloads` the downloads move on (`Demo/`, a file for each area). Xcode's previews
(`PagePreviews`) show single screens with it. Swift only overrides in a class, so each
area is a subclass of the one before it, and what several of them need is in `DemoBase`.
The demo has no Rust object behind it, and a function it doesn't override would crash the
app: a test in `crates/ffi/src/tests/demo.rs` finds those.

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
(see [Changes from other devices](servers.md#changes-from-other-devices)).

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

Without the server the pages fall back on `crates/ffi/src/downloads/offline.rs`, which
makes Home's rows, search results and what a title's page tells from the downloads alone.
A film's or episode's details are saved with its download; a show's are kept apart
(`downloads.shows`, the rules in `kuragari_core::downloads::series`, shared with the
desktop) and asked for when an episode is added or, for older downloads, once the server
is there. Loading the show's page renews them, and so does a look once a day. Pages ask `serverIsAway` first, so they
don't wait for a server that was away just now. `playsWithoutServer` is stricter, for a
tap on Play: it also counts a server that is only silent so far (see
[playback.md](playback.md)), and for a page that is still empty: `AppModel.whenSilent`
shows what is known of it while its request goes on. An error counts as "away" without a connection and for a
proxy's own answers (502 to 504, 520 to 530), not for a 500. While a download plays,
`downloadedNeighbours` says at once which downloaded episode is next, and `neighbours`
corrects that once the server has answered.
