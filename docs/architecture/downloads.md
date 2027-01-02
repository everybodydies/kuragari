# Downloads

Code: `crates/core/src/downloads/`, `src/downloads/`, `crates/ffi/src/downloads/`

How offline downloads work in both apps.

## What core does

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

## Rules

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
  The iPhone app makes a mark only once that report has ended, so that it can't
  arrive after the mark. So the report is given up as soon as the server counts as
  away (`Playback::server_is_gone`).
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
  `Downloads::marks_waiting` over what they show (`AppModel.marked`), also of a title
  that plays on after its mark; the desktop changes its cards itself.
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
  server had none for is asked about again after six hours. `fill_markers` does the
  same for the intro and credits markers, but as it asks for each title by itself, it
  waits longer after each try, from an hour to a month (`core/src/downloads/markers.rs`).
  `fill_songs` saves the names of an anime's opening and ending the same way.
  `trickplay::Previews` in the core picks where a player's pictures come from. A
  download has them saved, or `stills` makes them; it asks the server only when
  neither works.
  A stream takes the server's; if there are none, `stills` makes them only of the
  original file and not over cellular, as each picture loads a few MB.
- A newer file is only a hint (`Entry::newer`). "Download again" queues the entry again with
  its progress, and `Entry::old` keeps the old copy with its file and details. Until the new
  file is here the title plays from that one: whatever plays, or asks if something is here,
  goes by `Entry::copy` and `Entry::is_here`, not by `State::Done`. The new file gets another
  name, as pictures and subtitles are named after it. `Downloads::let_go` hands out the old
  files to delete once the new one is here, after playback if the old one still plays.
  Deleting the download takes both. Both count towards the space limit (`Entry::takes`). If
  only the new one fits, the old one is deleted first. If not even that, nothing happens, nor
  while downloads wait for Wi-Fi or the server doesn't answer: it is asked right before.
- "Auto-download newer files" (`auto_newer`, off by default) does the same unasked, at
  the end of each sync round (`Downloads::replace_next`). One at a time, and only with a free
  slot, a connection that may download, the server there and room for both copies: nobody
  asked, so no title may stop playing offline. The server is asked about it once more just
  before, and a file that changed in the last five minutes waits, as it may still be
  copied. `Entry::replacing` marks that one, so
  if it fails or is paused, the others keep their files. Watched ones, those left in the
  middle of another cut or downloaded in another quality, and any that play or have an Undo open keep the hint.

## Files on disk

Downloaded files are laid out like a Jellyfin library:

```
Movies/<Title (Year)>/<Title (Year)>.<ext>
Shows/<Series>/Season 01/<Series> - S01E02 - <Episode>.<ext>
Shows/<Series>/Specials/...
```

A second show or film with the same name gets a short id after its folder's
name, `Shows/<Series> [1a2b3c4d]`, as the folder holds its poster and backdrop.

There can be hundreds of shows and films. The desktop app reads the posters of
the first cards after the start and the others when the Downloads screen, or Home
or Search without the server, can show them, all off the UI thread
(`src/downloads/groups.rs`).

The server's pictures for the timeline are in `<file>.trickplay` beside the
video. The list doesn't mention that folder. While they are fetched it is called
`<file>.trickplay.part`.

Every name goes through `sanitize()`, which removes path separators,
control characters and leading / trailing dots and avoids Windows reserved
names, so a title from the server can't leave the download folder.
