# What Kuragari does

For Linux and for iPhone. Both apps have a feature unless it says *Linux* or *iPhone*. [BOTH-APPS.md](BOTH-APPS.md) compares the two in
detail, and the [user guide](USER-GUIDE.md) helps with the first steps.

[Your library](#your-library) · [Player](#player) · [Skipping](#skipping) ·
[Downloads](#downloads) · [Tracking](#tracking) · [Lists](#lists) ·
[Finding something new](#finding-something-new) · [Requests](#requests) ·
[Watch Together](#watch-together) · [When something is away](#when-something-is-away) ·
[The app](#the-app) · [Settings on Linux](#settings-on-linux)

## Your library

- **Sign-in:** to your Jellyfin server, with a password or Quick Connect.
- **Your own certificate:** Kuragari asks before it
  [trusts a server's own certificate](USER-GUIDE.md#trust-a-server-with-its-own-certificate),
  and warns you if it changes.
- **Home:** a banner, Continue Watching, Next Up, Airing this week, Favourites and
  what was added to each library. You choose the rows and their order.
- **Libraries:** sort them, jump to a letter, or filter by watched, favourites, genre,
  decade, rating, 4K and HDR.
- **Title pages:** seasons and episodes, cast, scores, file quality, similar titles and
  a film's collection. If there are several versions of a file, you pick one.
- **People:** everything in your library with someone from the cast.
- **Trailers and extras:** deleted scenes, interviews, creditless openings and more.
  They can't be downloaded and don't count as watched on your services.
- **Songs:** an anime's openings and endings. Find one on Spotify or YouTube, or copy
  its name. The player can show the one you hear (off at first).
- **Mark as watched:** an episode, a season, a series, or everything up to an episode.
  What you watch or mark on another device shows by itself.
- **Filler:** filler episodes of an anime say so, and the episode filter can hide them.
  The list comes with the app.
- **Delete from server:** a movie, series, season or episode, if your Jellyfin account
  may. It asks first, and you have 10 seconds to undo. With Seerr connected and allowed
  to manage requests, a whole title leaves Sonarr or Radarr too.

## Player

- **mpv inside:** it plays almost any file, and resumes where you left off on any device.
- **Audio and subtitles:** preferred languages, also per library. Your choice is
  remembered for each series.
- **Subtitle style:** font, size, colours, outline, background and position.
- **Timeline:** chapter marks, and preview pictures that also work offline.
- **Next episode:** starts by itself after a countdown, with an Up next list.
- **Speed, zoom and sleep timer**, and a way to shift audio or subtitles that are out
  of sync.
- **Sound:** mix down to stereo or 5.1. *Linux:* even out loudness, choose the audio
  output, and passthrough.
- **Streaming quality:** set a limit. *iPhone:* one for Wi-Fi and one for cellular.
- **Controls outside the app:** media keys, or the lock screen and headphones.
- **Picture in picture** *(iPhone)*
- **Ambient light** *(Linux)*: the picture's colours in the black bars.
- **For tinkerers** *(Linux)*: your own mpv shaders and options, and a performance
  overlay.

## Skipping

- **What:** intros, recaps, credits and previews. Each can be off, a button or
  automatic, also per series.
- **Where the marks come from:** your server (Jellyfin 10.10 or later), or the names of
  the chapters.
- **No marks?** Set a part once for the whole season, by chapter or by time. You can add
  parts of your own too.
- **Skipped too much?** You can take a skip back.

## Downloads

- **Watch offline:** movies, episodes, seasons or whole series, in the quality you pick,
  also per series.
- **Auto-download:** keeps the next unwatched episodes of a series ready, as many as you
  want. It can do the same for your whole Watching list on AniList, MyAnimeList or
  Simkl, and go on with the next season.
- **After watching:** keep downloads, delete them right away or after a set time, or keep
  only the last few. Each series can have its own choice.
- **Limits:** a space limit, 1 to 4 downloads at once, and waiting while on cellular.
- **Progress:** what you watch or mark offline is sent once the server is back. If another
  device got further, its place stays and you are offered yours.
- **Newer files:** Kuragari says when the server has a newer file, and replaces yours
  only when you ask or turn that on.
- **While the app is closed** *(iPhone)*: downloads go on. iOS decides when Kuragari may
  look for new episodes, which can take hours.

## Tracking

Connect AniList, MyAnimeList and Simkl, one or all of them. AniList and MyAnimeList are
for anime, Simkl is for movies and series too. Each needs a free app of your own there,
which you create once ([how](USER-GUIDE.md#connect-simkl-anilist-or-myanimelist)).

- **Updates by themselves:** finishing something marks it on your services, when the
  credits start or at 90 %. You can change both.
- **Watched elsewhere:** what you watch in another Jellyfin app goes there too. What you
  watched before connecting a service isn't sent, and marking something unwatched doesn't
  take it off.
- **Right season:** anime is matched season by season. If a match is wrong, Fix match
  corrects it or turns tracking off for that title.
- **Ratings:** from 1 to 10 or 1 to 100. Kuragari can ask when you finish something.
- **Rewatch:** start a series or season again, and AniList and MyAnimeList count it.
  Simkl keeps each rewatch apart if you turn that on, which needs Simkl PRO or VIP.
- **You choose:** which service hears about which library.

## Lists

- **All in one:** your lists from every service together, each title once. Sort and filter
  them, also by what your library has or lacks.
- **Edit:** status, score, episodes, finish date and notes, or take a title off. AniList and
  MyAnimeList also have the start date and rewatches.
- **Anime on several services:** change them together or each on its own. Only what you
  change is sent.

## Finding something new

- **Search:** your library, your lists, AniList, Simkl and what you can request, all at
  once. You choose the order.
- **Discover:** this season's anime and the next, what is trending, what comes out soon,
  and picks based on your scores.
- **Browse:** the whole catalogs of AniList and Simkl, by genre, year and format. Anime
  also by season, back to 1960.
- **Calendar:** new episodes and requests by week, with "Finale" on a season's last
  episode. *Linux:* also by month.
- **Pages for titles you don't have:** description, trailer, characters, where to watch,
  related titles, Request and Add to Planning.
- **More about an anime:** the manga or novel it is based on, when its season ends, and
  what people you follow on AniList think of it.
- **Open in:** a title's page on AniList, MyAnimeList, Simkl or Seerr.

## Requests

Connect [Seerr](USER-GUIDE.md#connect-seerr) with its address and API key.

- **Request** movies and series from Home, Search, your lists and a person's page, with
  the seasons and quality you want.
- **Next season:** near the end of a season, Kuragari offers to request the next one, or
  does it by itself.
- **All requests:** see where each one stands. Approve, decline, retry or delete them, as
  far as your Seerr account may.

## Watch Together

Create or join a group through Jellyfin's SyncPlay. Play, pause, seeking and the queue
stay in sync, also with Jellyfin's own web and mobile apps. Your Jellyfin account needs
SyncPlay access, which is on by default.

## When something is away

- **Jellyfin:** Home and Search show your downloads, and pages you had open before open
  again. Your lists and requests keep working.
- **A tracking service:** updates, ratings and list changes wait, also after a restart,
  and are sent once it is back.
- **Coming back:** Kuragari keeps trying, and open pages then load what they miss.
- **Damaged data:** Kuragari keeps a daily copy of its settings, accounts and download
  list. It takes over from there what can't be read, and says so if something is lost.

## The app

- **Notifications:** new episodes, requests that arrived and finished downloads, each with
  a switch. *Linux:* only while Kuragari is open, and for new versions too.
- **Hide spoilers:** for episodes you haven't started.
- **Look:** accent colour and card size. *Linux:* also a black background, and watched
  marks that can be hidden.
- **Screen readers:** both apps work with one.
- **Keyboard** *(Linux)*: [shortcuts](KEYS.md) on every screen. Press `?` to see them.
- **Updates** *(Linux)*: the AppImage installs new versions with one click.
- **Move your settings:** export them to a file and import it on another device. Sign-ins
  aren't in it.

## Settings on Linux

The iPhone has most of these too, in fewer sections. Both have a search that finds any
setting, and most numbers take a value of your own under "Custom…".

| Section | What you set there |
|---|---|
| General | Your Jellyfin account, notifications, messages in the app, new versions |
| Playback | Next episode, skipping, when something counts as watched, streaming quality, buffer |
| Player controls | Skip lengths, rewind when resuming, chapter marks, click to pause, maximum volume, speed, fullscreen |
| Languages and subtitles | Preferred languages, when to show subtitles, languages per library |
| Subtitle style | Font, size, colours, outline, background, position, styled subtitles |
| Audio and video | Audio output, channels, loudness, passthrough, hardware decoding, deinterlacing, ambient light |
| Appearance | Accent colour, black background, card size, reduce motion, watched marks, hide spoilers, what a click does |
| Home and Discover | The banner, the rows and their order, the order of search results |
| Downloads | Folder, quality, downloads at once, space limit, cellular, what happens after watching |
| Auto-download | Your Watching lists, how many episodes, newer files |
| Tracking | AniList, MyAnimeList and Simkl, ratings, rewatches, which library goes where |
| Seerr | Its sign-in, where its titles show, what is picked when you request, the next season |
| Advanced | mpv options, export and import, image cache, reset, log |
