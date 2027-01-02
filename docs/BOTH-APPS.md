# The desktop app and the iPhone app

Which app has which feature, so the two stay level. [FEATURES.md](FEATURES.md)
says what each feature does, and [ACTIONS.md](ACTIONS.md) which menus, swipes and
buttons each place has.

Look here before you suggest, ask about or build a feature: it may be there
already, or left out on purpose. Search for the thing itself ("poster",
"speed", "chapter"), as a row can be under another heading than you expect. If
it isn't here, look in the code too, and add the row that was missing.

Change this list in the same pull request as the feature. A new feature gets a
line even if it is only in one app: under "iPhone" it says **Yes**, **Part**
(and what is missing), **Not yet**, or **Doesn't fit** (and why).

## Jellyfin

| Feature | Desktop | iPhone |
|---|---|---|
| Sign in with a password | Yes | Yes |
| Trust a server that made its certificate itself, after a question with its fingerprint; a warning once it has another one | Yes | Yes |
| See that trust and take it back in Settings, for Jellyfin and Seerr | Yes, under the account and on Seerr's card | Yes, in Settings under your account, and in Settings > Seerr |
| Quick Connect | Yes | Yes |
| Home: Continue Watching, Next Up, Airing this week, Favourites, Recently Added for each library, and Seerr's rows | Yes | Yes |
| Choose and order Home's rows, hide the banner | Yes | Yes |
| Choose what clicking a Continue Watching card or an episode does: play, or open the details, also offline | Yes, two settings | Yes, two settings, in Appearance |
| Airing this week on Home: what you watch or plan to on your services | Yes | Yes |
| An anime's next episode on its page, with how many there will be and when the season ends | Yes | Yes |
| When the season of another running show ends, in the details of its page, with Simkl | Yes | Yes |
| Newly added titles in Home's banner while there is nothing in progress or next up | Yes | Yes |
| Go round in the banner: after the last title comes the first | Yes | Yes, but with VoiceOver on it ends there |
| Libraries with sort | Yes | Yes |
| Filters: watched, favourites, genre, decade, rating, 4K and HDR | Yes; in an open collection only watched and favourites | Yes, in libraries and in an open collection |
| Go to the last title of a library, also when not all are loaded | Yes, with `End` | No: an iPhone has no such key. The last letter at the right edge comes close |
| Choosing the open page again in the navigation goes to its top, in the Calendar to today | Yes, in the rail or with its key | Yes, by tapping its tab |
| Coming back to a library shows it where you were | Yes, each library, also after another one was open | Yes, but another library picked in the title starts at its top |
| Jump to a letter in a library | Yes, by pressing its key | Yes, with the letters at the right edge |
| Title pages with seasons and episodes | Yes, every episode of a season | Yes, side by side from the next one, with the whole season as a list a tap away |
| The first tap on an episode highlights it, the second plays it | Doesn't fit: pointing at an episode already highlights it, and one click plays | Yes, where they are side by side, also the downloaded ones. In the season's list one tap plays |
| Details of a single episode | Yes, a page of its own, with the previous and next one a click away | Part: a sheet with its whole text and Play, from "Episode Details" in its menu |
| An episode's page has the show's picture as its background | Yes, with the episode's own picture where the poster would be | Yes, with the episode's own picture in the row of its season, which starts at it |
| Play from the start, although it was started | Yes, a button on the title's page, and in the menu of its cover, episode or download | Yes, in the "…" of a movie, and in the menu of its cover, episode or download |
| Pages opened from Home's banner are there at once, loaded ahead unless over cellular | Yes | Yes, also those of the first cards in Continue Watching and Next Up, and pages that were open before |
| Home is there at once as the app starts, as it was last, and refreshes | Yes | Yes |
| Home shows where a title was left here as soon as the player closes, also while the server doesn't answer; one watched to its end leaves Continue Watching | Yes | Yes |
| Libraries, the Calendar and Lists are loaded before they are first opened | Yes, unless over cellular | Yes, on Wi-Fi; of the libraries the one open last |
| Pick which version (file) of a title plays and downloads | Yes | Yes |
| A title's own logo in place of its name, if the server has one | Not yet: Home's banner and title pages show the name | Yes, on Home's banner and title pages |
| Cast, and pages for people | Yes | Yes |
| Titles to request on a person's page | Yes | Yes |
| A film's collection, More like this | Yes | Yes |
| Trailer of a title in the library: a file on the server plays, a link opens its page | Yes, a link opens in the browser | Yes, in the "…" of its page; a link opens inside the app, filling the screen |
| Extras of a movie, series or season (deleted scenes, interviews, creditless openings) in a row on its page, to play and mark watched | Yes; they can't be downloaded | Yes; they can't be downloaded |
| File quality, when it ends, and the Details panel on title pages | Yes | Yes |
| Search | Yes, narrowed to movies or series, and to what is in the library or can be requested | Yes; only what the library has can be narrowed, to movies, series or episodes |
| Recent searches, of each Jellyfin user their own | Yes | Yes |
| Songs: the openings and endings of an anime by name; a press finds one on Spotify or YouTube or copies its name, as you set | Yes, in the sliders menu of its page and in the player's settings menu | Yes, in the "…" of its page and of the player |
| Trailer, characters, where to watch, related and similar titles, for a title the library lacks | Yes, with the seasons of a series Seerr knows | Yes, with the seasons of a series Seerr knows. For a title of Seerr's own rows, related and similar titles come from AniList or Simkl once one is connected |
| Where a title the library lacks stands on your lists, with your own score | Yes | Yes, behind the bookmark on its page |
| A title's line from a tracking service stays while that service doesn't answer | Yes | Yes |
| Open Browse from a genre, on the page of a title the library lacks | Yes | Yes, from the line with its genres |
| Download from a poster's menu | Yes: movies, episodes and all of a series | Yes: movies, episodes and all of a series |
| A menu on every poster and episode: play, mark watched, favourite, download | Yes, by right-click or the Menu key | Yes, by holding it; episodes in a list can be swiped too |
| Home, an open library, title or person and the Calendar load again by themselves when you watch or mark something on another device, or once offline progress has synced | Yes, and when a notification for new episodes comes; after a pause on the other device once the window comes to the front | Yes; after a pause on the other device once the app is opened again |
| A Home row that can't be loaded stays as it was | Yes | Yes |
| Load a page again by hand | Yes, with `F5`, on Home, libraries, the Calendar, Lists and Requests | Yes, by pulling it down; on a title's or person's page that closes it, and they load again by themselves |
| Banner on Home moves on by itself | Yes, every 8 seconds | Yes, every 8 seconds; not while a finger is on it or the page moves, with Reduce Motion, VoiceOver or Switch Control |
| In a banner wider than 1920 px, the picture keeps its sharpness at the right and melts into its own colours | Yes, on Home and a title's page | Doesn't fit: no screen is that wide |
| Remove from Continue Watching | Yes | Yes |
| Delete a movie, series, season or episode from the server, if your Jellyfin account may. It asks first, a whole series for its name too, and Undo stops it for 10 seconds. With Seerr connected as someone who manages requests, a whole title leaves Sonarr or Radarr as well | Yes, in the menu behind the sliders button of the title's page, and in an episode's menu there | Yes, in the "…" of the title's page, and in an episode's menu there |
| Favourites | Yes, a heart on the title's page | Yes, in the "…" of the title's page |
| Mark an episode, season or series watched, or unwatched again, which keeps when and how often it was played | Yes | Yes, episodes also in the season's list |
| Mark one season, or all of them without the Specials, watched or unwatched from the series' page, also once all of them are watched | Yes | Yes |
| Mark everything up to an episode watched, with Undo | Yes | Yes |
| Undo after marking one movie or episode watched, back to where it was left, also when it was watched before | Yes; on its own page only if it had been started | Yes |
| Rewatch | Yes | Yes. Each app goes on only with what was started in it |
| "Start a rewatch?" when the first episode of a finished series is played | Yes | Yes. Neither asks in Watch Together, offline or for a movie |
| Keep rewatches on Simkl (PRO and VIP) | Yes | Yes, under Settings > Simkl |
| Watch Together | Yes | Yes. Leaving the app, a call or the sleep timer pauses only the iPhone; it catches up afterwards. Outside a group the video pauses while the sheet covers it |

## When something can't be loaded

| Feature | Desktop | iPhone |
|---|---|---|
| The page shows what it has and loads the rest by itself, when the service says or after growing pauses | Yes, on every page and in the list editor and request sheet | Yes, on every page and in the list editor and request sheet |
| Home without a connection | Yes, made of all downloads that can play, whatever the filters on the Downloads page hide | Yes, made of the downloads, when the app starts without one; a Home that was loaded before stays |
| Search without a connection | Yes, in the downloads | Yes, in the downloads |
| One notice when Jellyfin, Seerr or a tracking service can't be reached, which shrinks to a small sign; pressing it tries again | Yes, in the side bar | Yes, above the tab bar |
| A grey line in Search and the Calendar says whose titles are missing | Yes | Yes |
| While Jellyfin is away, titles, seasons and library lists that were loaded since the app was started open again, and other titles with what is known of them; Play is dimmed for what isn't downloaded | Yes | Yes |
| Lists from AniList, MyAnimeList and Simkl and the pages from Seerr keep loading while only Jellyfin is away | Yes | Yes |
| Play on a page that was open when the server went away starts the downloaded episode | Yes, the one its button names if it is downloaded | Yes, the next one of the downloaded |
| Request and all that goes through Seerr is dimmed while it is away, and a web trailer without internet | Yes | Yes |
| Settings say when Seerr or a tracking service can't be reached, and when it is back | Yes, with an amber dot | Yes, with a warning sign |
| Once a service is back, open pages load what they miss at once, and waiting updates to the tracking services are sent | Yes | Yes |
| A page that still shows what it had says only after 10 seconds that it couldn't be refreshed | Yes | Yes |
| The Calendar's notice about what is missing can be closed | Yes | Yes, and it scrolls away |

## Player

| Feature | Desktop | iPhone |
|---|---|---|
| Resume, and progress sent to the server | Yes | Yes |
| A video stops the moment it is closed | Yes | Yes. Its last picture stays while the player slides away |
| Where a streamed video stopped is kept while the server is away or has ended the sign-in, and sent later | Yes | Yes |
| Send what was watched offline while the app is closed | No, the next time it's open | Yes, when iOS lets it, which can take hours; otherwise the next time it's open |
| Rewind when resuming: continuing a video, and the whole length after every pause, unless it hasn't played since it was moved | Yes; not after a pause in Watch Together | Yes; not after a pause in Watch Together |
| Audio and subtitle tracks, speed | Yes | Yes |
| With "Only for other languages", the subtitles go by the audio you switch to, until you pick some or turn them off | Yes | Yes |
| Keep the speed for the next videos you start | Yes, a setting, until the app is closed | Yes, a setting, also after the app was closed |
| Hold for 2× speed | Yes | Yes, a finger on the picture; not in Watch Together |
| Italic, outline colour and no styling at all, for subtitles | Yes | Yes |
| Subtitles in the black bars under the picture | Yes | Not yet: they stay in the picture, so that they can move when it fills the screen |
| Even out loudness | Yes | Doesn't fit: the iPhone's build of the video player has no filter for it |
| Mix down to stereo or 5.1, and even out the volume of that | Yes | Yes |
| Blu-ray subtitles (PGS) and other picture subtitles stay complete after a jump | Yes | Yes |
| Next episode with a countdown | Yes | Yes |
| The next downloaded episode is there at once without the server | Yes | Yes. It is also offered when the server goes while a download plays, instead of one that isn't downloaded |
| A next episode you had already started goes on where you left it, for a group too | Yes | Yes |
| Choose how long that countdown is, or turn off going on by itself | Yes | Yes |
| No countdown once the episode is over: the next one starts at once, also after a skip | Yes | Yes |
| Go to the previous or next episode | Yes, with buttons and keys | Yes: the next ones from the Up next list, the previous one in the "…" menu, and both from the lock screen or headphones |
| Go back or forward by one frame while paused | Yes, with `,` and `.` | Doesn't fit: no keyboard |
| Go to a chapter | Yes, with buttons for the previous and next one | Yes, from a list of them |
| Go back after a long jump, to where you were | Yes, with `U`: after more than 30 seconds on the timeline, with a number key or to a chapter | Yes, after a minute or more on the timeline |
| Skip intros, recaps, credits and previews | Yes | Yes |
| Skip them in a download without the server, also when it only found them after the download | Yes, once the app was open online since | Yes, once the app was open online since |
| A skip button nobody presses leaves after 5 seconds, or as long as you set, and comes back with the controls | Yes; `Enter` skips meanwhile too | Yes; with VoiceOver or Switch Control it stays |
| The skip button keeps clear of subtitles | No, it only reaches the end of very long lines | Yes, it sits just above two lines while subtitles are on |
| Set a series' parts to skip yourself | Yes | Yes |
| Always skip the first or last chapter as a part | Yes | Yes |
| Add parts of your own to skip, with a name | Yes | Yes |
| Skip automatic parts that follow straight on each other (a preview, then the intro) in one go, with one countdown; can be turned off | Yes | Yes |
| A ♪ beside the skip button when the song of an anime's opening or ending is known, and its name on the timeline; off at first | Yes; pointing at it shows the name, `H` finds the song | Yes; the first tap shows the name, the second finds the song |
| Take back skips in a row (a recap, then the intro): together if they were skipped in one go, else one by one | Yes | Yes |
| Take back a jump over a part that moves around | Yes | Yes |
| After going back from a part marked by time, ask whether it is somewhere else; once closed, not again for that part of the season | Yes | Yes |
| Pausing calls off a skip that counts down; the button stays | Yes | Yes |
| So does jumping elsewhere: on the timeline, with the skip buttons or to a chapter | Yes, also with the keys | Yes, also with a double tap and from the lock screen |
| The next episode over the credits, with a way to watch them | Yes | Yes |
| The next episode over the last seconds of an episode without credits | Yes, with "Stop after this" | Yes, with "No Countdown After the End" on; else it comes up once the episode is over |
| Languages, also per library, and track choices kept per series | Yes | Yes |
| Choose how far the skip buttons go | Yes, a short and a long skip | Yes, from 1 second to 10 minutes; also for a double tap and the lock screen |
| Chapter marks | Yes | Yes |
| Preview pictures on the timeline, also offline | Yes: the server's, which are saved with downloads, else made on the computer (for a stream only of the original file and not over cellular) | Yes, the same way, while a finger moves along it |
| A stream that breaks off, or a downloaded file that isn't whole, says so and doesn't go on to the next episode | Yes | Yes |
| Try again after an error | Yes, also with the server converting the video | Yes, also with the server converting it; not in Watch Together, which has gone on |
| After a special, the next unwatched episode, or the player closes if there is none | Yes | Yes |
| Up next list | Yes, without the server the downloaded episodes | Yes, without the server the downloaded episodes |
| Streaming quality limit | Yes | Yes, one for Wi-Fi and one for cellular |
| A video the server converts keeps the subtitles inside it, and plays the audio you picked or prefer | Yes | Yes |
| Switch the audio of a video the server converts | Yes; the video goes on in a new stream. Not in a group | Yes; the video is opened again at the same spot. Not in a group |
| Resuming or jumping in a video the server converts lands right at the spot | Yes | Yes |
| Choose when an episode counts as watched | Yes, any percentage | Yes, from a list or any percentage of 50 or more |
| Count a title as watched when the app itself is closed or crashes during the credits | Yes, at the next start | Yes, at the next start |
| Go on by itself after a call, an alarm or Siri stopped it | Doesn't fit: nothing takes the sound there | Yes, if iOS says so and the app wasn't left meanwhile. Watching together waits for Play |
| Controls outside the app (lock screen, media keys) | Yes | Yes, and the sound can go on there |
| Zoom, sleep timer, audio and subtitle sync | Yes; zoom fills the window or goes up to 200 % | Yes; zoom only fills the screen, by pinching too |
| Subtitles stay in place when the player's controls show | Yes | Yes |
| Subtitle style | Yes | Yes, with fonts that iOS has; size and position in the player too |
| Buttons that leave by themselves (Undo, Go back) stay longer with VoiceOver or Switch Control | Doesn't fit: the app can't tell whether a screen reader is on | Yes |
| Double tap to skip | Doesn't fit: made for touch | Yes |
| Two-finger tap to pause and play, without showing the controls | Doesn't fit: made for touch, and a click or `Space` does it | Yes |
| Own shaders and mpv options, performance overlay | Yes | Doesn't fit: made for a computer |
| File info while a video plays | Yes | Yes, in the "…" menu |
| Ambient light: the picture's colours in the black bars | Yes | Not yet |
| Settings for hardware decoding, deinterlacing and the size of the buffer | Yes | No such settings. On Wi-Fi up to two minutes are loaded ahead, over cellular and in Low Data Mode 10 seconds |
| Wait for 5 seconds of video after playback ran dry, so it doesn't stop again at once | Yes | Yes |
| The controls go after 3 seconds, and not while paused, with a menu open or while the timeline or volume is held | Yes, and the mouse pointer goes with them, also when it rests on them | Yes |
| The next episode starts without the controls | Yes, when it starts by itself; they show while it loads for longer than a moment. With its name for 2 seconds, also after Next, Previous and a pick in the list; not in Watch Together | Yes, with its name for 2 seconds; not in Watch Together, nor with VoiceOver or Switch Control |
| Fullscreen, and whether a video starts and ends in it | Yes, two settings | Doesn't fit: videos always fill the screen |
| The screen stays on while a video plays | Yes | Yes |
| Finer moves along the timeline with the finger away from it | Doesn't fit: a mouse is exact | Yes |
| Speed, subtitles and sleep timer show on their buttons | Yes | Yes |
| Picture in picture: the video goes on in a small window over other apps | Doesn't fit: it's a window of its own already | Yes: by itself when you leave the app while it plays, which a setting turns off, and from the "…" menu; not in Watch Together, and not for Dolby Vision with subtitles on, which pauses as before. At the end of an episode the window closes, and the next one waits in the app. iOS can turn it off for all apps (Settings > General > Picture in Picture) |
| Send the video to a TV with AirPlay | Doesn't fit: AirPlay is Apple's | Not yet: the video player's support for it is new, and with subtitles on the iPhone would have to convert the video |
| Volume in the player | Yes, the app's own, and above 100 % up to a limit you set | Yes, the iPhone's, so not above its loudest |
| Audio output, passthrough | Yes | Doesn't fit: iOS decides these |

## AniList, MyAnimeList and Simkl

| Feature | Desktop | iPhone |
|---|---|---|
| Sign in, and send what you finish | Yes | Yes |
| MyAnimeList with an app of your own there, beside the others or alone: lists, editor, ratings, updates, rewatches | Yes | Yes |
| Discover, search and airing times with only MyAnimeList connected, from AniList's public data | Yes | Yes |
| Use an app registration of your own on Simkl or AniList | Yes | Yes |
| Open the privacy policy where a service is connected, also Seerr | Yes | Yes |
| Paste an AniList token when signing in through the browser fails | Yes | Not yet |
| Changes wait while a service can't be reached, with a button to send them now | Yes | Yes |
| Stop updates to one service without signing out | Yes | Yes |
| Send what you mark as watched | Yes | Yes |
| Rate from 1 to 100 in the quick Rate sheet | Yes, a setting | Yes, in Settings > Tracking |
| Change or remove a rating | Yes | Yes |
| Rate a title the library lacks | Yes, with Rate on its page or in the list editor | Yes, with the star on its page or in the list editor |
| Send what was watched in another Jellyfin app | Yes, looks every 10 minutes | Yes, looks when you open the app |
| Status on a title's page for each service, and ratings | Yes | Yes |
| AniList scores out of 100, MyAnimeList's and Simkl's out of 10 | Yes | Yes |
| Your own score on covers | Yes | Yes |
| Average score on each service among the facts on a title's page | Yes, except on a downloaded series' page | Yes |
| What a title is based on, beside those scores and among its details: a manga or novel with its AniList score for anime, for other titles only what kind of work it is | Yes, named on hover, and a click opens the work on AniList, or on MyAnimeList when only that is connected; except on a downloaded series' page | Yes, named with a tap, and a tap on that opens the work on the same site |
| How a Japanese title is read, in Latin letters below it among the facts on a title's page: from AniList, or converted if it is all in katakana | Yes | Yes |
| People you follow on AniList, on an anime's page | Yes | Yes |
| Offer to rate what you finished | Yes | Yes |
| Fix match | Yes, in the sliders menu of a title | Yes, in the "…" of a title, and in plain sight when Simkl doesn't know it |
| Open a title of the library on AniList, MyAnimeList, Simkl or Seerr, those that are connected and have it | Yes, with "Open in" in the sliders menu of a title, in the browser | Yes, with "Open in" in the "…" of a title, in a sheet |
| Choose which service hears about which library | Yes | Yes, in Settings > Tracking > Libraries |
| Lists: every service's lists in one, matched to the library by season, and by part of a season | Yes | Yes, the list picked from a menu on the switch over the tab bar. A tap on a title the library lacks opens its page from AniList or Simkl, with Request; holding it offers Request too. A title in the library is marked watched on its own page |
| Choose where anime goes: a switch for each service, and whether an edit changes them together. Once the services left are all switched off, they count as on | Yes | Yes |
| AniList's lists are saved and show at once at the next start | Yes, and Discover and anime pages too | Yes, and Discover too. Simkl's lists are saved too, but show once Simkl has said what changed |
| List editor: status, score, episodes, rewatches, dates and notes, and taking a title off | Yes | Yes, from Lists, from the bookmark on a title's page, also of one the library lacks |
| Put a title on Planning from its cover | Yes, with the bookmark on it | Yes, by holding it |
| Sort lists, and filter them by type, service and what the library has | Yes | Yes |
| Discover, and browsing AniList and Simkl by season, genre, format and year | Yes | Yes |
| "In library" on titles that are on the server | Yes, in words | Yes, as an icon |
| One search over your library, your lists, Seerr, AniList and Simkl | Yes | Yes, each in a section of its own with two rows and "Show More" |
| Choose the order of the search results | Yes, in Settings > Home and Discover | Yes, in Settings > Home and Discover |
| AniList and Simkl apart in the search results, or in one section | Yes, in Settings > Home and Discover | Yes, in Settings > Home and Discover |
| Titles the library already has under AniList and Simkl in Search too, marked as in the library, so a wrong match hides nothing | Yes | Yes |
| The anime lists that match your library are checked once a day, also while the app stays open | Yes | Yes, when the app comes to the front too |
| One page for an anime on several services: where it stands on each that has it, and a link to its website there | Yes | Yes, from Lists, Discover, Browse, Search and the Calendar |
| Order and hide the rows of Discover | Yes, in Settings > Home and Discover | Yes, in Settings > Home and Discover |
| Calendar of AniList's airing anime, new episodes of the library's series and Seerr's requests, each episode once | Yes, by week or month | Part: no month grid (too small on an iPhone); a week across the top jumps to a day instead |
| Coming back to the Calendar keeps your place; choosing it again in the navigation while it is open goes back to today. Left at today, it is at today on a later day too | Yes | Yes |
| Sort and filter the Calendar by source, type and status | Yes | Yes |
| "Finale" on a season's last episode, in the Calendar and Airing this week | Yes | Yes |

## Seerr

| Feature | Desktop | iPhone |
|---|---|---|
| Connect with an address and API key | Yes | Yes |
| Request from Search and from Home's rows (Trending, Popular, Coming Soon) | Yes, with a button on Seerr's covers; titles from the lists, AniList and Simkl have it in the menu, with `R` and on their page | Yes, on a title's page; holding a cover, or a title in the Calendar, offers it too |
| Choose seasons and quality | Yes | Yes |
| Request a later season or part ("Cour 2") from AniList or Simkl: only its season is ticked, or the sheet says that Seerr doesn't list it yet, that it is part of a season you have or asked for, or that the season isn't certain | Yes | Yes |
| "Requested" on an anime from your lists, Discover or Search only for the season that was requested | Yes | Yes |
| Searching for a season or part by its own name finds the series under "Request" | Yes | Yes |
| Search says how many titles it leaves out under "Request" for being in your library, with Show and Hide | Yes | Yes |
| Missing seasons on a series' page, without those in your library that Seerr hasn't found yet | Yes | Yes, in the menu of the season's name |
| A title's window on Seerr, also for one in your library: request more of its seasons, and see who asked for the others. Approve, decline, retry or delete those requests, as far as your account may | Yes, with "Manage on Seerr" in the title's menu, and with "Requested" on the page of one you don't have | Yes, with "Manage on Seerr" in the "…" of the title's page, and with "Requested" on the page of one you don't have |
| List of requests: approve, decline, retry, delete, and only your own | Yes | Yes |
| How many requests wait for your answer | Yes, on Downloads in the rail, where the Requests tab is | Yes, on Home's Requests button |
| A request that can't reach Seerr says that it wasn't sent, with Try again | Yes | Yes |
| Missing films of a collection | Yes | Yes |
| Open a Seerr title as Lists does | Yes, on the same page with the list editor | Yes, on the same page with the list editor |
| Open a title the library lacks on Seerr's own site, or Seerr's search for its name if it isn't found | Yes, with "Open in" in the sliders menu of the page | Yes, with "Open in" in the "…" of the page |
| Request with one click, or ask for the quality first | Yes, from a cover; on a title's own page Request always opens the window | No: Request always opens the sheet, with the quality and a series' seasons |
| Choose which seasons are ticked at first, and whether Seerr shows in Search and on title pages | Yes | Yes |
| Request the next season near the end of one, two episodes before the last or as many as you pick: asked, automatic or off | Yes, on the Up next card, then on a card once the player has closed | Yes, in a message as the episode ends, then on a card once the player has closed |

## Downloads

| Feature | Desktop | iPhone |
|---|---|---|
| Download a movie, an episode, a season or a whole series, and watch offline | Yes | Yes |
| See only your own progress in Downloads, not what another user watched of theirs | Yes | Yes |
| Play a download of another user on this computer or iPhone without changing what that user has watched | Yes | Yes |
| A download starts without waiting for a server that doesn't answer | Yes | Yes |
| Title pages of downloads without the server: description, facts and cast | Part: series; a movie has no page then | Yes, series and movies |
| Go on while the app is closed | No | Yes, also while the iPhone is locked: iOS moves the videos. On iOS 26 and later the queue goes on too, with its progress on the lock screen, unless iOS or the user stops that (Settings > Downloads says when iOS didn't allow it); then, and before iOS 26, the next ones may wait until it charges on Wi-Fi or the app is opened |
| Quality and space limit | Yes | Yes |
| Wait while the disk is full, and carry on once there is room | Yes, with a notice on the Downloads page | Yes |
| Smaller downloads keep the subtitles, the audio track picked for the series or in your language, and your other preferred languages | Yes | Yes; the other languages come once the video is there, so with the app closed they may wait until iOS finds time |
| Stream although there is a download | Yes, a setting | Yes, a setting |
| Leave out subtitle files beside the video | Yes, a setting | Yes, a setting |
| Pause or resume all downloads at once | Yes, with a button | Yes, with a button that is one or the other |
| Undo after deleting or adding downloads | Yes | Yes |
| Mark a downloaded movie, or the downloaded episodes of a series, and make it a favourite, from its menu in Downloads | Yes | Yes |
| Space used and free, on the Downloads page | Yes | Yes |
| Say so when a downloaded file is gone, and take it back once it is there again | Yes, when it is played and within about 15 minutes | Yes, when the app starts or comes back |
| Choose the folder downloads go to, and open it | Yes | Doesn't fit: an app on an iPhone has its own folder |
| Numbers of your own in settings (quality, space, days, countdowns, subtitle size) | Yes | Yes, with "Custom…" at the end of each list |
| A downloaded series' page with the tracking services, cast and similar titles | Yes, the same page as online | Yes, the same page as online |
| See only what is downloaded of a series | Yes, with the filter of the episodes. The list has them all together, as on the iPhone | Yes, with the filter of the season's list. The page has all episodes together, each with its size or how far its download is, and opened from Downloads it starts at the next downloaded one |
| Sort and filter the episodes of a season: first or last first, unwatched, watched, in progress, only downloaded | Yes, on the series' page, until it is left | Yes, in the season's list, until it is left |
| "Filler" or "Recap" on the episodes of an anime that a list in the app marks so | Yes, on the series' page and the episode's own | Yes, on the series' page, in the season's list and in "Episode Details" |
| Hide filler episodes | Yes, with the same filter | Yes, with the same filter |
| Choose how many download at the same time | Yes, 1 to 4 | Yes, 1 to 4, also while the app is closed |
| Wait while on cellular | Yes, off by default | Yes, on by default |
| Keep a series' next episodes downloaded | Yes, in the Download menu on its page, whose icon shows when it is on | Yes, in the download menu on its page, whose icon shows when it is on |
| Set a series' auto-download to "As in Settings", so it follows the number there | Yes | Yes |
| Download an episode again when you set it back to unwatched, also in another Jellyfin app, while its series auto-downloads | Yes, also when later episodes fill the total: nothing is deleted for it | Yes, the same |
| Look for new episodes while the app is closed | No | Only when iOS lets it, which can take many hours |
| Auto-download the AniList or MyAnimeList Watching list | Yes | Yes |
| Auto-download the Simkl Watching list | Yes, with its own switch | Yes, with its own switch |
| Go on with the next season when one on those lists runs out | Yes, a setting, on by default | Yes, a setting, on by default |
| Keep auto-download on when deleting a series | Yes, a setting | Yes, a setting |
| Delete after watching, right away or after hours or days, also per series | Yes | Yes |
| Delete all watched episodes of a series at once, while others aren't watched yet | Yes, in its menu in Downloads | Yes, in its menu in Downloads |
| Keep a download while it plays again | Yes | Yes |
| Delete when completed and rated, or ask without a tracking service | Yes | Yes |
| Quality per series | Yes | Yes |
| Select several downloads, to pause, resume or delete them | Yes, series, movies or a series' episodes | Yes, series, movies or a series' episodes |
| Select several episodes of a season, downloaded or not, to download, delete or mark them watched or unwatched | Yes, on the series' page, also to pause or resume them | Yes, in the season's list, also to pause or resume them |
| See on a title's page how far its downloads are, a series' together | Yes, a line in the Download button | Yes, a ring in the download button |
| Size, speed and time left, or why it failed, under each episode and movie | Yes | Yes |
| See when the server has a newer file, and download it again | Yes: under the episode or movie, in the menus and on the title's page | Yes: under the episode or movie, in the menus with Delete and on the title's page |
| Auto-download newer files | Yes, a setting, off by default | Yes, a setting, off by default |
| Go on watching the old copy offline until its newer file is here | Yes | Yes |
| A movie or downloaded episode finished while Jellyfin is away goes to Simkl, AniList and MyAnimeList at once if its match is certain, and otherwise once Jellyfin is back | Yes | Yes |
| Keep what was watched offline when the file on the server was replaced | Yes | Yes |
| Mark a movie, episode, season or series watched or unwatched while the server is away: it shows at once and is sent when the server is back | Yes, with Undo | Yes, with Undo |
| Watched on without the server, but another device got further meanwhile: that place stays, and a message offers the one from here | Yes | Yes |
| See which downloads have progress that still has to sync | Yes, an icon before the size, with a tooltip, about 2 seconds after the video was closed | Yes, an icon after the size, as soon as on the desktop |
| Sort downloads by date, title or size, and filter them by watched and auto-download | Yes | Yes |
| Downloads page with posters | Yes, always | Yes, as it comes; the filter menu switches to a list |

## App

| Feature | Desktop | iPhone |
|---|---|---|
| Notifications of new episodes, arrived requests and finished downloads, each with a switch | Yes, while Kuragari is open; finished downloads only while its window isn't in use | Yes, while it is closed; new episodes and requests when iOS lets the app look |
| Turn off the short messages in the app that only confirm something, by what they are about: sync, lists and ratings, requests, downloads | Yes, in Settings > General | Yes, in Settings > Notifications |
| What you watch while the sign-in of Simkl, AniList or MyAnimeList has expired is sent once you sign in again to the same account, after a message with Undo that says what and where. Disconnect in the service's settings drops it instead | Yes | Yes |
| See in a message where an episode or movie you finished was noted on Simkl, AniList and MyAnimeList, each with its logo | Yes, and on the "Up next" card once an episode has ended | Yes, only as a message |
| Notifications of new versions | Yes, unless a package manager installed Kuragari | Doesn't fit: an app on an iPhone can't install its own update |
| Check now for a new version, also with its notifications off | Yes, unless a package manager installed Kuragari | Doesn't fit: Feather checks |
| Install a new version with one click | Yes, on Linux when it runs as the AppImage | Doesn't fit, for the same reason |
| Only install an update that Kuragari's maker has signed | Yes | Doesn't fit: Feather and similar apps install it |
| Read what is new in a version | Yes, on GitHub's Releases page, not in the app | Yes, in Feather |
| An address that signing apps such as Feather install new versions from | Doesn't fit: Feather is only for iPhones | Yes |
| Accent colour, card size, hide spoilers | Yes | Yes |
| Hide spoilers in the player: an episode that was new when it was opened stays without its name until it is opened again | Yes, in the controls, Up next, the episode list, the system's media controls and the Watch Together window | Yes, in the controls, Up next, the episode list, the Watch Together sheet and on the lock screen |
| Read an episode's details with hide spoilers on: opening them shows its name, picture and text | Yes, on its page | Yes, in the sheet |
| Black background, and hiding watched marks and episode counts | Yes, three settings | No settings, left out on purpose: always black, and marks always show |
| Messages stack: the newest in front, two more behind it, none lost, and all to read by spreading them out | Yes, with the pointer or `F8`; Undo's time stops meanwhile | Yes, with a tap; Undo's time goes on |
| Several messages about the same thing become one, such as synced episodes | Yes | Yes |
| Send a message away early | Yes, with its button, by throwing it away with the mouse in any direction, or with `Delete` | Yes, by swiping it aside |
| Reduce motion | Yes, own setting | Yes, follows iOS |
| Icons that move when something is switched on: watched, auto-download, copied, requested, a download that starts or is there, volume, the player's jump buttons | Yes | Yes, except requested, whose change only fades |
| Export and import settings, in one kind of file | Yes; of the mpv options in it, only harmless ones | Yes; mpv options in it don't count here |
| Clear the image cache | Yes | Yes, in Settings > Downloads |
| Saved pictures are forgotten after 150 days at the latest, as TMDB asks | Yes, each on its own | Yes, all together |
| Reset all settings | Yes | Yes |
| A search that finds any setting | Yes, and it goes to the setting | Yes, it opens the page the setting is on |
| Go on after the saved data was damaged, from a daily copy | Yes | Yes |
| A log file with crashes, to send with a problem | Yes, in Settings > Advanced | Yes, shared from Settings > Help and About; crashes outside the shared Rust code are only in iOS's own crash reports |
| Help and about: version, credits, reporting a problem | Yes | Yes |
| Keyboard shortcuts, and a list of them with `?` | Yes, for every layout and for small keyboards | Doesn't fit: no keyboard |
| Works with a screen reader | Yes | Yes, with VoiceOver, and with larger text |
| Mouse buttons for back and forward | Yes | Doesn't fit: made for a mouse |
| Pages stay upright when the device is turned; only videos play on the side, and a trailer on the web both ways | Doesn't fit: a window has the shape you give it | Yes |
| Runs on | Linux; Windows and macOS are planned | iPhones with iOS 18 or later; iPad comes later |

## In neither app

| Feature | Why |
|---|---|
| Switching between several Jellyfin users | Left out on purpose. After signing out, someone else can sign in |
| Live TV and music | Not there: music libraries don't show |
| Plex and Emby | Kuragari is made for Jellyfin only |
