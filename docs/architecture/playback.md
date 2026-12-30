# Playback

Code: `src/player/`, `src/video.rs`, `crates/core/src/play.rs`, `crates/core/src/together.rs`, `crates/stills/`, `ios/Kuragari/Player/`

How a video starts, plays and counts as watched, for both apps.

## From Play to watched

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
   track remembered for the show wins over both. For audio, mpv has its language
   before it opens the file, as which subtitles show depends on what is heard. A
   remembered track is matched by language and
   title, then by whether it is forced or a file, then by its place among
   tracks alike. With "Only for other languages", picking another audio track
   chooses the subtitles again (`subtitle_for_audio`), unless some were picked or
   turned off in this video or for the show before. mpv can't tell that a subtitle file is forced, so that comes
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

## Pictures for the timeline

Pictures of a video for a timeline the server has none for. `Maker` opens the
video in a second, silent mpv of its own (`vo=null`), jumps to the keyframe
before the time asked for and takes a `screenshot-raw` at the picture's size.
It decodes on the CPU: for one picture that is quicker than starting up the
hardware decoder, and it makes no difference for 10-bit H.264. The video closes
after 20 seconds without a question. HDR is brought down to SDR in `hdr.rs`, as
the iPhone's mpv has no zimg to do it. In `crates/ffi` it is only there for iOS,
where mpv comes with MPVUI at link time (`crates/ffi/src/stills.rs`): on other
systems the Swift generator would need an mpv to run. Its own tests cover it.

## Watch Together (SyncPlay)

- While in a group, the player asks `syncplay` first: play, pause and seek
  become requests to the server, and the server's commands (each with a
  `When` time) drive mpv for every member.
- Before playing, each member reports Buffering, then Ready once the file
  is loaded, so the group waits for slow members.
- Small drift is corrected with playback speed, large drift with a seek.
- The websocket stays open while signed in and reconnects with backoff
  (1 s doubling to 30 s, see [Changes from other
  devices](servers.md#changes-from-other-devices)). The server takes a member with a lost connection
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
