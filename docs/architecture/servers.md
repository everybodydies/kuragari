# Jellyfin and other services

Code: `crates/jellyfin/`, `crates/reach/`, `crates/trust/`, `crates/core/src/certificates.rs`, `crates/core/src/away.rs`, `crates/core/src/again.rs`, `src/again.rs`, `src/late.rs`

How both apps talk to Jellyfin, notice that a service is away and ask again.

## The Jellyfin client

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
- `mark_library` and `library_changed` (`unchanged.rs`) tell whether a kept library is
  still right, with three small requests: the server's clock, how many titles there are
  and how many were saved since. A scan saves every title, so the next look finds a
  change.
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

## A server with its own certificate

When the device doesn't trust a server's certificate, the user can (`crates/trust`,
`kuragari_core::certificates`). This never turns the check off:

- Trust is for one whole certificate (its SHA-256) at one server (host and port). The
  device's own check comes first, so a certificate it trusts needs no question, also in
  place of one that the user trusted. That the server has the certificate's key is
  always checked.
- `trust::secure` gives a `reqwest` client this check. Every client that talks to
  Jellyfin or Seerr, or loads pictures, needs it. TLS sessions aren't resumed, as that would
  skip the check.
- A check isn't told the port. So `trust::is_beside` keeps Jellyfin's client from asking
  another port of a server that only the user trusts.
- A certificate that is turned down is noted, and `certificates::question` makes the
  question of it. `Error::refused_by` and `seerr_link::State::refused` say when to ask:
  before a password or key is sent. `certificates::on_news` tells when a server in use
  has another one than was trusted, once for each, and the app then warns by itself.
- mpv can't be told to accept one certificate. So `PlaybackStart::for_mpv` gives it an address on
  this device for such a server, and `trust::relay` passes the video on over a
  checked connection. Each address holds a random key and leads only to that server.
- On the iPhone, iOS loads pictures and downloads itself and asks `TrustedByUser` about
  a certificate that it doesn't trust.
- Trust goes with the server: `certificates::tidy` runs after each sign-in, sign-out and
  change of Seerr. Connections that are open outlive `certificates::stop`, so the apps then
  make their clients anew (`Client::anew`).

## When a service can't be reached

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
requests keeps its pause. What the apps say about it is one notice for all of them: when it shows and its words are
`kuragari_core::sign`'s, which each app tells what it hears (`src/sign.rs`, `AwaySign` in `crates/ffi/src/reach.rs`).
`crates/ffi/src/reach.rs` tells Swift which of the
four are away. On the desktop `src/internet.rs` finds out whether there is any internet
at all; on the iPhone the system says so.

### What the server said before

`Client::remembered` is the Jellyfin client while the server is away: it asks nobody and
answers from what was said since the app was started (`crates/jellyfin/src/memory.rs`), only in
memory and only for the same account. Pages ask through `away::or_remembered`, which also
goes by it when the server leaves a request without an answer for some seconds and a small
check too: one that is only slow is waited for. A page that
nothing is known of isn't waited for once another request has failed (`away::unless_gone`):
it says so, and asks again when the server is back.

It also keeps the same list from being asked for twice at once: `Client::episodes_along`,
for the ratings and lists on a show's page, waits for the page's own list of the season
if that is on its way (`crates/jellyfin/src/on_its_way.rs`).

- It is for showing only. Nothing may be decided, sent or saved by it: what changed elsewhere
  isn't in there. That is why `anime_match::library` gives the last library while the server
  is away, and `library_now`, which auto-download goes by, fails.
- What it doesn't know is `Error::NotRemembered`, which counts as away.
- A list is remembered whole only if its query says `for_page`. Of every title in any other
  list what the list told is kept, for a page that was never opened.
- A mark made since is in every older answer too.

## Asking again: what a page couldn't load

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

When a page says that a load failed is `src/late.rs` on the desktop and `saysLate` on the
iPhone. A load the user started calls `late::asked` first, so its failure is said at once.

## Changes from other devices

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
