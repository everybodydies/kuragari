# What Kuragari does

Every feature and setting, for looking things up. The
[README](../README.md) has the short version, the
[user guide](USER-GUIDE.md) the step-by-step help and [KEYS.md](KEYS.md) the
keyboard shortcuts. What the iPhone app has of this is in
[BOTH-APPS.md](BOTH-APPS.md).

## Features

- **Jellyfin**: sign-in with a password or Quick Connect (remembered in the OS
  keychain), home (Continue
  Watching, Next Up, Recently Added per library), library grids with sort and
  "Unwatched" filter and a key for every letter, details pages (movies, shows with seasons and episodes,
  one episode with the previous and next one beside it),
  search, playback with resume, one audio & subtitles menu, volume,
  chapter marks and preview pictures on the seek bar (chapter name on hover;
  pictures from the server, saved with downloads, else made from the video),
  progress reporting back to the server (kept and sent later when it is away),
  what you watch or mark on another device showing on the open page by itself,
  mark watched / unwatched (an episode, a
  season, the whole show, or everything up to an episode),
  auto-play of the next episode with an up-next countdown, intro / recap /
  credits / preview skipping (Jellyfin 10.10+ media segments, else
  chapter names) with its own choices per show, and parts you set yourself
  once per season by chapter, as always the first or last one, or by time, also
  extra ones of your own, an Up next list, and a streaming quality limit.
  What plays also shows in your system's media controls, and media keys
  work.
- **Trailers and extras**: a title's page has a Trailer button when Jellyfin
  has one, as a file (plays in Kuragari) or as a link (opens the website). The
  row Extras has the deleted scenes, interviews, behind-the-scenes videos,
  creditless openings and so on of a movie, a show and its seasons. They
  can't be downloaded, and don't count on Simkl or AniList.
- **Playback settings** in the player: speed, zoom, sleep timer, audio and
  subtitle sync, audio output, loudness, channels, your own mpv shaders
  (`.glsl` files in the `shaders` folder of the data folder), ambient light
  in the black bars, a performance overlay, file info and the list of
  keyboard shortcuts.
- **Simkl**: sign-in in your browser; movies and episodes are marked watched when you
  finish them (when the credits start if they are marked, otherwise at
  90 %; both can be changed). The Simkl status on a title's page opens its
  entry, which links to the title on simkl.com.
- **Airing this week**: a row on Home with the shows in your library that have
  an episode in the next seven days, out of what you watch or plan to on
  AniList and Simkl. A season's last episode says "Finale", here and in the
  Calendar: for anime once AniList knows how many there are, and for other
  shows when Simkl is connected and says so.
- **AniList**: sign-in in your browser; finished anime episodes update your
  list progress. TVDB / TMDB ids are mapped to AniList with the community
  anime lists (Fribb/anime-lists + Anime-Lists/anime-lists), checked for
  changes once a day, including
  episode offsets for split seasons. The started and finished dates are
  filled in where they are empty, but never changed.
- **MyAnimeList**: the same for your anime list there, with AniList or without
  it. You sign in with a free app of your own on MyAnimeList. It gives apps no
  airing times and no seasons to browse, so with MyAnimeList alone those come
  from AniList's public data. An anime that only MyAnimeList has shows in your
  lists too.
- **Watched elsewhere**: what you mark as watched, or watch in another
  Jellyfin app (also while Kuragari is closed), goes to your services
  too. One switch in Settings > Tracking turns this off. What was watched
  before you connected a service isn't sent, and marking something
  unwatched doesn't take it off any of them.
- **Rewatch**: a finished series gets a Rewatch button (the whole show or
  one season). Its episodes become unwatched on Jellyfin, auto-download
  fetches them again, and AniList and MyAnimeList switch to Rewatching with the
  first episode and count one more rewatch at the last. For a film it plays from
  the start and counts there. With **Keep rewatches on Simkl** in
  Settings > Tracking, Simkl keeps each rewatch apart too, with its own dates
  and progress, and films watched there get the button too. That is off at
  first and needs Simkl PRO or VIP. Playing the first episode of a finished
  series asks "Start a rewatch?" too: all seasons, only this one, or just play
  it, which counts nothing. Films and other episodes don't ask.
- **Lists**: the Lists item on the rail has your lists on every service
  in one: anime as AniList has it (or MyAnimeList without it), movies and shows from Simkl, each title
  once. Filter & sort narrows it by type, by service and by what your
  library has. While one service is down, the others' titles still show.
  Discover has AniList's and Simkl's picks on one page. Settings puts its rows
  (Trending movies on Simkl, This season and so on) in your order and hides those
  you don't want.
- **One search**: Search goes through your library, your lists, the titles you can request and everything else on AniList and Simkl,
  each in a section of its own. The services are asked once you pause typing.
  AniList and Simkl have a section each, or share one where an anime on both
  shows once. If one service is down, the other's titles still show. Titles
  your library has show there too, marked "In library". You choose the order
  of the sections in Settings.
- **Anime on several services**: an anime has one editor for AniList,
  MyAnimeList and Simkl. It shows AniList's entry (or MyAnimeList's without
  it) and says what the others have and what a save changes there. Only what
  you change is sent, and what differs stays until you make it the same. Add to
  Planning goes to all of them, or says that one has no entry for it. Settings >
  Tracking > Anime has a switch for each service, and one to change them
  together or each on its own. If you disconnect the last one that is on, the
  others get your anime again, and their switches show it.
- **One page per anime**: an anime your library lacks opens the same page from
  AniList and from Simkl. It says where it stands on each service and links to
  its page on their websites.
- **What it is based on**: beside the scores on a title's page, an icon
  stands for what it was made from, such as a manga, a book or a game. Hover over it, or tap it on the
  iPhone, to see what it is. For anime that is the manga or novel, with its own
  score on AniList and its name. For movies and other shows it is only the kind
  of work, such as a book, when TMDB says so. Click the icon, or tap what the
  iPhone shows, to open the manga or novel on AniList.
- **Your lists and your library**: each list is split into what your library
  has and what it lacks, with Seerr's Request in the menu (right-click) of the
  missing titles. An anime season counts as missing while the library only has
  other seasons of its show, and one part of a season while it only has the
  other. It can be ordered by last update, title, your score, the
  average score or progress. Every cover shows the service's average score,
  out of 100 on AniList and out of 10 on the others, and beside it yours in the
  accent colour once you rated the title. Discover and Browse show both too.
- **Discover**: this season's anime and the next, what is trending, picks from
  what you scored highest, what comes out soon and the best rated. With one
  service connected, it has that one's rows.
- **Browse**: Discover's See all opens the
  services' whole catalogs, with Movies, Shows and Anime to switch between.
  Movies and shows are Simkl's; anime is AniList's when it is connected, any
  season back to 1960. Genre, year, format and order narrow it down. A search
  finds titles on your lists or not, and goes along to another kind.
- **AniList at once**: your AniList lists, Discover and anime pages show what
  Kuragari last knew as soon as you open them, also right after the start or
  while AniList is down, and update when AniList answers. What you change in
  Kuragari shows everywhere straight away.
- **Anime pages**: titles you don't have open on their own page in the app,
  with synopsis, trailer, characters, where to watch, the rest of the
  franchise, Request and Add to Planning. With both AniList and Simkl
  connected, a button opens the other one's page for the same anime.
- **People you follow**: an anime's page shows who you follow on AniList that
  has it on a list, with their status, episodes watched and score. Click
  someone for their AniList profile. Simkl has no way for apps to read this.
- **List editor**: put a title on any list of a service, change its
  score, episodes watched, finish date and notes (on AniList and MyAnimeList also rewatches
  and the start date), or take it off your list, from the service's pill on
  its page or a card's menu. Only what you change is sent. While a service
  is down, your change waits and goes there when it's back, also after
  a restart. The same goes for Add to Planning.
- **Ratings**: a Rate button on movie and series pages (for a downloaded
  show offline too) sends a 1 to 10
  score to Simkl (the movie or whole show), AniList and MyAnimeList (the movie
  or the season picked on the page), and shows the score you gave. Rate on 1 to
  10 or 1 to 100 (Settings > Tracking): AniList gets the exact score,
  the others the score rounded to 1 to 10. The service's pill on the page has the
  score you gave there. Finishing a movie or a season you
  haven't rated offers to rate it once the player closes (Settings >
  Tracking turns that off).
- **Delete from server**: a movie, a show, a season or an episode, from the title's
  page, if Jellyfin lets the account. It says what goes, asks for a whole show's
  name, and sends nothing before 10 seconds of Undo are over. With Seerr a whole title
  leaves Sonarr or Radarr too, so it isn't downloaded again.
- **Open in**: the page of a title in your library on AniList, MyAnimeList, Simkl or
  Seerr, from the sliders menu on its page. It lists those that are connected and
  have the title. AniList and MyAnimeList open the season picked on the page.
- **Fix match**: when a service has the wrong title for a movie or
  series, Fix match in the sliders menu on its page (or M) searches the service for the right
  one, or turns tracking off for it there. AniList and
  MyAnimeList are set together per season, with the episode the season starts at in the entry; Simkl for the whole show,
  or per season when you pick an anime entry. Updates still waiting to be
  sent move to the new match. Your choice is used for
  status, updates and ratings from then on. What was sent to the wrong
  title before stays there until you remove it on the service's site.
- **Seerr**: API-key sign-in; search shows "Request" results next to your
  library, with a season picker for shows and a quality choice (the
  profiles in your Radarr or Sonarr) for each request. A title from AniList
  or Simkl that is a later season ticks only that season, and one that Seerr
  doesn't list yet says so. Titles you have are left out of "Request", with a
  line that shows them. Home adds Trending, Popular
  and Coming Soon rows with a Request button on each poster. Click a cover
  for the page Lists has for that title, with the same list editor, or for
  what Seerr knows when no service has it. A button there opens
  the title on your Seerr's own site, or its search if it isn't found. The Requests tab in Downloads lists
  every request with where it stands, and lets you delete, retry, approve or
  decline them as far as your Seerr account may. A request made while Seerr is
  away is kept and goes out once it is back. Two episodes before the end of a
  season, or as many as you pick, Kuragari offers to request the next one if it
  isn't on your server, or requests it by itself.
- **Downloads**: download movies, episodes or whole seasons and watch them
  offline; progress made offline syncs back when the server answers (on the
  iPhone also while the app is closed, when iOS lets it), also when
  the file there was replaced meanwhile. If another device got further in the
  same title, its place stays and a message offers yours. "Mark watched" and
  "Mark unwatched" work without the server too: they show at once and are sent
  when it's back, unless the title was played on another device since. With a newer file on the server the
  download says so and offers "Download again"; nothing is replaced by itself
  unless "Auto-download newer files" is on in Settings. A
  show can be synced (Sync on its page): its next 1 to 10 unwatched
  episodes stay downloaded and the next ones download as you watch. An episode
  you set back to unwatched downloads again.
  Deleting a whole show turns that off for it too (a switch in Settings).
  Settings can do the same for your whole Watching list on AniList, MyAnimeList,
  Simkl or several, with a number of episodes per show and a total for all of them.
  A show on several lists counts once. When a season
  runs out, it goes on with the next one (a switch in Settings).
  Watched downloads can be kept, deleted right away, deleted a set time
  after watching, or trimmed to the last few per show; Settings has the
  default and each show can override it. A change that would delete
  downloads asks first. A space limit holds new downloads back when there's
  no room (nothing is deleted for it), 1 to 4 download at the same time
  (2 by default), and a show can have its own download quality, from the Quality row of its download menus. Downloads can also
  wait while you're on cellular, a phone's hotspot or a metered network (off
  by default). A show with downloads has a switch on its
  page, Downloaded or All episodes: Downloaded has the episodes on this
  computer, with Select, Delete and the show's download settings. Without the
  server the page shows that side, and keeps the series'
  description, facts and cast, so it reads the same offline. Search
  covers your downloads while the server can't be reached. Right-click any
  movie, episode or show to download it. Right-click a
  download to play it (also from the start), mark it watched, make it a favourite,
  pause or delete it, or select several and pause, resume or
  delete them together. The iPhone app downloads films, episodes, seasons and
  whole shows too, goes on while it is closed, and plays them offline, with
  quality, space limit, downloads at the same time and "Don't download over
  cellular" (on by default there). It keeps a show's next episodes downloaded, deletes after watching,
  has a quality per show and selects several, like the desktop app. In a season's list you can also select
  episodes to download or mark watched or unwatched. New
  episodes are found when you open it. While it's closed, iOS decides when it
  may look, so that can take many hours. The Watching lists, "Delete
  when completed", and sorting and filtering work there too. While the server
  can't be reached, its Home and Search show what is downloaded, and title pages
  keep their description, facts and cast.
- **Cast pages**: click someone in a title's cast to see everything in your
  library with them, and with Seerr connected, titles to request.
- **Watch Together** (Jellyfin SyncPlay): create or join a group from the
  rail or the player. Play, pause, seeking and the queue stay in sync for
  everyone in the group, also with Jellyfin's web and mobile apps. Your
  Jellyfin account needs SyncPlay access (on by default; Dashboard > Users).

## Settings

Settings has thirteen sections, and a search that finds any setting. Number
settings take a value of your own under "Custom…".

- *General*: your Jellyfin account; notifications for new episodes of shows
  you've started, Seerr requests that arrived, finished downloads and new
  versions of Kuragari, each with its own switch (they come while Kuragari is
  open, those of finished downloads only while you use another window, and a
  click opens the title, or where to update; on macOS they show as
  Terminal's, as there is no app bundle yet); four switches for the short
  messages in the app that only confirm something (sync, lists and ratings,
  requests, downloads); the list of keyboard
  shortcuts, the version (with an Update button when a new one is out, which installs it on Linux), the
  data folder and credits.
- *Playback*: what clicking an episode does, auto-play next, its countdown and
  whether that may still run once the episode is over, skip intros / recaps / credits /
  previews (each off, button, automatic, with an optional wait first, and
  connected ones in one go), how long an unused skip button stays, the
  "count as watched" mark (the start of the credits, or a percentage; also
  when the app was closed or crashed after it, then at the next start),
  streaming quality and buffer size.
- *Player controls*: short / long skip lengths, rewind when resuming
  (a stopped video, or after a pause), chapter marks, click to pause, maximum volume, keep speed, fullscreen behaviour.
- *Languages and subtitles*: preferred audio and subtitle languages, when to show
  subtitles, remembering track choices per show, and languages per library.
- *Subtitle style*: font, size, colour, bold / italic, outline, background box,
  position, black bars and ASS override, with a preview that stays in sight.
- *Audio and video*: audio output, channels (original / 5.1 / stereo), downmix
  normalisation, loudness levelling, passthrough, hardware decoding,
  deinterlacing and ambient light.
- *Appearance*: accent colour, black (OLED) background, card size, reduce
  motion, watched / unwatched badges and hide spoilers.
- *Home and Discover*: the banner, what clicking a Continue Watching card does,
  which rows Home and Discover show and their order, the order
  of the search results, and AniList and Simkl apart or together there.
  A wide screen fits more cards in a row instead of bigger ones.
- *Downloads*: folder, quality, waiting while on cellular, downloads at the
  same time, space limit, playing the downloaded copy, and what happens to downloads after watching.
- *Auto-download*: your Watching lists, and every show that keeps its
  next episodes downloaded.
- *Tracking*: the sign-ins to AniList, MyAnimeList and Simkl, whether what you watched elsewhere is
  synced, ratings, and which service hears about which library.
- *Seerr*: its sign-in, where its titles show (the library, search),
  what is picked when you request, and whether the next season is requested
  while you watch.
- *Advanced*: extra mpv options (one `option=value` per line), export your
  settings to a file and import them on another computer (without sign-ins),
  clear the image cache, reset settings, the log and debug logging.

## Damaged data

Kuragari keeps a daily copy of its settings, accounts and download list. When the
file they are in turns out damaged at a start, it takes over what can still be
read and the rest from the copy, and says so if something is lost. Updates that
waited for a tracking service are not taken from the copy, because they may have
been sent since. The damaged file stays beside the new one.

## Offline and retries

Tracker updates and ratings go through a local queue (SQLite), so nothing
is lost when you are offline or a service is down: they retry with backoff.
An episode watched from Downloads while Jellyfin can't be reached waits in
the queue too (matching it to the services needs its series from the
server) and goes out once the offline progress has synced.

Kuragari notices when Jellyfin, Seerr or a tracking service can't be reached, also
when only a proxy in front of it still answers. Settings show which one it is.
Kuragari goes on asking, and at once when you come back to the app. As soon as
the service answers, open pages load what they miss and waiting updates are
sent.

A page that couldn't load everything shows what it has and gets the rest by
itself while it is open: as soon as a tracking service said it may ask again,
otherwise after pauses that grow (up to a minute for Jellyfin and Seerr, 10
minutes for the tracking services). It stops when you leave the page. A sign-in
that no longer works needs you, so there the message stays.
