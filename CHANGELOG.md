# What's new in Kuragari

For both apps, on Linux and on the iPhone. A change that is only in one of them
says so.

## Not released yet

### New

- Songs lists the openings and endings of an anime. One press finds a song on Spotify
  or YouTube, or copies its name. You find it in the menu of an anime's page and in the
  player's menu. If you turn on "Show songs while playing" in the settings, a note beside
  the skip button and the timeline name the song that plays.
- The Download menu of a series begins with the next episode, so one can be downloaded
  without looking for it.
- Kuragari can connect to a Jellyfin or Seerr server with its own security
  certificate. It shows you the certificate and asks before it sends your password,
  trusts only that one, and warns you if it changes. You can take this back in
  Settings.
- Messages can be thrown away with the mouse, in any direction. (Linux)

### Better

- A cover opened from the Calendar now fades into your library's one while the
  page opens, instead of changing once the page is there. (Linux)
- On very wide screens, the big pictures on Home and on a title's page stay
  sharp: they stand at the right and melt into their own colours. (Linux)
- The pop-up menus have colour now, in the accent you picked in Settings. (Linux)
- "Skip cancelled", "Countdown stopped" and "Stops when this ends" now show at the
  bottom of the player, near the buttons they are about. (Linux)
- The icon for the manga or novel an anime is based on opens MyAnimeList if that is
  connected and AniList isn't. Point at it to see where a click leads; on the iPhone,
  tap it.
- A special is called "Special 1" instead of "S0 · E1", and one that stands among the
  episodes of a season says "Special" there.
- The subtitles in the player's menu are named by their language, and by their format
  only where two would look the same. The button "Skip Parts" under the timeline is
  now "Parts to Skip". (iPhone)
- If a server can't be reached, the message also names the port to check.
- Icons move as you switch something on: the tick of Watched draws itself, the arrow of
  a download falls in as it starts and as it is done, auto-download's arrows make half a
  turn, and Copied's tick pops in. Nothing moves with Reduce motion.
- The volume's icon changes wave by wave, the arrows of the jump buttons go round with
  each jump, and the arrows of a request turn while it is sent. (Linux)
- The arrow of a jump button turns around the middle of its ring. (iPhone)
- Without a keychain, Kuragari says which programs keep your sign-ins. (Linux)

### Fixed

- The watched badge pops in again when a menu marks something as watched. (Linux)
- A long tooltip near the top of the window is no longer cut off. (Linux)
- The Calendar's hint names MyAnimeList beside AniList, and the list of keys no longer
  cuts off a line (the keys: Linux).
- Seerr at home connects with a short address such as `192.168.1.20:5055`, and with
  the address of any of its pages. If it doesn't work, Kuragari says what to check.
- The player's position no longer jumps ahead for a moment when you go back right
  after a skip. (iPhone)
- "Tap on an Episode" in Settings says that on a series' page the first tap picks an
  episode, and VoiceOver counts a single episode right. (iPhone)

## 0.9.0 (2027-01-02)

The first version, 0.9.0, and still a beta. What Kuragari can do:

- Play your Jellyfin library with mpv, the video player inside it: resume, pick
  audio and subtitles, and skip intros, recaps, credits and previews. If a series
  has none marked, set them yourself.
- Keep your lists on AniList, MyAnimeList and Simkl up to date when you finish an
  episode, and change them in one place.
- Request what your library lacks through Seerr, down to the season.
- Download movies, episodes and whole series, and have the next episodes arrive by
  themselves. What you watched offline is sent once you are back online.
- Find new anime by season, and see in the calendar what airs next.
- Watch together with friends, through Jellyfin's SyncPlay.

It runs on Linux and on iPhones with iOS 18 or later.
[All features](https://github.com/everybodydies/kuragari/blob/main/docs/FEATURES.md)
