# Player

Code: `ui/player.slint`, `ui/player-menus.slint`, `ios/Kuragari/Player/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

- Video fills the window on `#000`, edge to edge. Controls float over a bottom gradient
  with no bar behind them: elapsed time, a full-width seek bar and the
  time remaining, then one row with previous, chapter back, jump back,
  play/pause, jump forward, chapter forward and next on the left, and
  volume, speed, up next, audio & subtitles, playback settings and
  fullscreen on the right.
- Top bar: the same back button as on the pages (`FloatingBack`), then the title (18 px) over the episode line.
  Watch Together sits top right: a quiet icon when you're alone, an
  accent-bordered button ("Friday movie night · 3 watching") in a group.
- Transport: solid glyphs in `text` with softly rounded corners and no
  discs behind them (`TransportIcon`), evenly spaced, so they carry over
  any picture. Play/pause leads by size alone: a 34 px glyph in a 52 px
  target, the others 26 px in 44 px. The jump buttons show their length
  inside a circular arrow (back uses the short jump, forward the long one,
  both from Settings). The double arrows step chapters and only show for a
  file that has them. Hover is a `fill-3` square, as on every icon button. The buttons on the right
  keep the app's line icons: they open things, the solid ones move the
  video.
- Narrow windows drop what another place offers too: under 780 px the
  volume slider and speed (in the settings menu), under 620 px the chapter
  buttons (PgUp / PgDn), under 520 px mute (M).
- Playback settings (O): one 380 px menu, 40 px rows of icon, name, and
  either the value with a chevron or a switch, under small headings
  (Playback, Picture, Sound and subtitles, More). The last row opens the
  key list. A row opens its choices in
  the same frame, with a back arrow in the header; picking returns to the
  list so the new value shows. Shaders add up, so that page stays. Sync
  pages step 50 ms, with the value in `accent` while it isn't 0; Enter
  keeps it and goes back, 0 sets it back to 0. A switch
  that is on tints its icon `accent`. The button carries the 2 px accent
  mark while the sleep timer runs. Speed, zoom, sleep timer, sync, audio
  output, shaders and the overlay live only here, and Songs, for anime, opens the
  [sheet of its page](songs.md); autoplay, loudness and
  channels are the same settings as in Settings.
- Up next list (Q, episodes only): a 400 px list with the episode playing on
  top ("Now playing" in `accent`), then those after it: 96 px still, title,
  length, "Watched", progress. A click plays one from where it was left.
  The header says whether they play automatically. Hide spoilers blurs the
  stills of episodes not started.
- Performance overlay: a `glass` panel under the title, level with the HUD
  and drawn, like it, over the top scrim so its lines stay clear; updated once a
  second; it stays when the controls go.
- Ambient light: a 16×8 average of the picture, stretched over the window
  at 45 % behind the video, so its colours fall into the black bars. Only
  drawn while there are bars. Off by default.
- Every control (the speed chip included: a 44 px player button with the
  rate as its face; the seek bar, volume slider and Skip card too) is a
  Tab stop with the app's 2 px ring, a tooltip naming its action and key,
  shown on hover or focus, and an accessible label. Focused, the volume
  slider takes ←/→ (±5); the seek bar leaves the arrows to the player
  keys. Menu rows under the keyboard cursor take the same ring, inset 2 px.
- The audio and subtitles button carries a 2 px accent mark while
  subtitles show, and its tooltip names the tracks ("Japanese · English
  subtitles") on its second line; under 640 px that adds "Press ? for all
  keys".
- The audio and subtitle lists are each as wide as their longest row (160 to
  300 px; a longer name wraps to a second line, then is cut). Rows are
  measured at the picked weight, so a pick never changes the width. Where the
  two don't fit side by side they stack, or in a low window (under 520 px)
  share the width.
- A forced track carries a "Forced" badge at the right of its row, the same
  outline as the file-quality badges, so it stays put when a long name is cut.
  It is left out when the track's own title says "forced" along with something
  else; a title that says only that gives way to the badge.
- Seek-bar hover: the server's trickplay frame or one made from the video (192 px
  wide) over the chapter name and time; until the one for the pointer's place is
  there, the last one stays at 35 %. A lighter wash marks the track up to the
  pointer.
- Volume runs to the "Maximum volume" setting; past 100 % the fill turns
  accent with a tick at 100 %. Stepping up (wheel, ↑) stops at 100 %
  ("Volume 100% · up again to boost") until input pauses for 600 ms.
- Menus open above their button with right edges lined up, and take the
  arrow keys, Tab and Enter while open. The Skip and Up next cards step
  aside for any open menu and their countdowns wait; the Up next list says
  so. They do the same once the seek bar's preview touches them, until the
  pointer leaves the bar; Enter or Esc brings them back first. A list taller
  than the window has room for scrolls. Under 680 px the audio and subtitle
  lists stack, or, in windows under 520 px high, sit side by side, narrower.
- One HUD pill at a time for transient changes. Volume, speed and the
  audio and subtitle track show at the top centre; jumps, and what
  the Skip and Up next cards and the song's note say ("Skip cancelled", "Countdown stopped"), show at the
  bottom centre, 20 px over the controls. A jump says
  first what it was, in 600 ("−10 s", "50%", a chapter's name, which is cut when
  it is too long), beside it in `text-secondary` where it landed. After a jump of more than 30 s the way
  back stands apart behind a 1 px line for 4 s: the key `U` as a cap and "Back to
  27:25". A click on the seek bar shows only that part. `,` and `.` step one frame while paused and
  need no words; while it plays the pill says "Pause to step by frame".
  The jump pill keeps that height with the
  controls hidden, and moves up over the seek bar's hover preview, a toast,
  and any menu, Skip or Up next card or centre status it would touch. In a
  window too low for that it stays away, and U still works; what a card says stands at the top then. In a narrow
  window, what a card says waits until the card, or its
  "Cancel", has faded out from under it.
  Toasts are for things outside the player.
- Holding Space or the left mouse button for 400 ms plays at 2× until it's
  let go, then returns to the chosen speed (the speed chip keeps showing
  that one). The controls leave and the HUD keeps a badge up for the whole
  hold: the fast-forward icon and "2×". Other HUD messages take its place
  for their 1.4 s. A shorter press is still a click or tap, so Space pauses
  when it's let go; resuming acts on the press. Refused in a Watch
  Together group, with the usual notice.
- Loading, buffering and Watch Together waits show a spinner beside the
  text, once the wait has lasted 350 ms (a shorter one brings up neither
  the pill nor the controls). A failed or broken-off stream dims the
  picture (`#00000080`) and shows a centred panel with the reason in plain
  words naming the server, "Back" (Esc) and "Try again" (Enter; after a
  break-off "Try again from 27:25"); no other
  playback key acts while it shows. Buttons in the player carry no key
  caps (the way back in the jump pill does); the `?` sheet lists the keys. The panel
  holds one lead action (primary, Enter) and one second choice (secondary)
  on the right, and at most one more way out apart on the left (ghost).
  When mpv couldn't open a server stream that wasn't already a transcode:
  "Open details" (other versions) | "Back" and "Try with transcoding",
  which asks the server again with direct play and direct stream off (Try
  again after it keeps transcoding). Not for downloads, offline or in a
  Watch Together group. When that isn't on offer retrying fails the same
  way, so Back leads: "Try again" | "Open details" and "Back". Offline or
  signed out: "Try again" | "Back". The audio / subtitle menu scrolls to
  keep the keyboard cursor in view.

- Keys: see [KEYS.md](../KEYS.md); `?` shows them in a sheet over the video.

### Animations

| What | How |
|---|---|
| Into the player | Lights down, then up on the video: the page, rail and back button fade out (110 ms), the dark ground lifts off the video over 420 ms, and the controls fade up 260 ms after the click |
| Out of the player | The controls fade out in 160 ms while the dark ground comes back over the video (200 ms); the page then rises in as usual |
| Player controls | Come up fast and leave gently: in, a 200 ms fade (out quint) while the top bar drops 8 px and the bottom row rises 12 px (also on every opening, 260 ms in, with the lights-up); an idle hide fades over 320 ms (ease-in) as both ease back out. The Skip and Up next cards rise with them (240 ms out quint) and drop a beat after (60 ms delay, 320 ms ease-in-out), so they never dive into the fading row. Keyboard jumps glide the seek thumb like a click (140 ms out quint); volume steps glide 120 ms. They go 3 seconds after the last movement, key or press, and the pointer with them, also when it rests on them; a held seek bar or volume slider, a pause and an open menu keep them. Hidden, they leave clicks and the wheel to the video. A control with keyboard focus hands it back to the video as they hide |
| Jump buttons | The arrow goes round once with each jump of its length, by click or key while the controls show (500 ms), around the middle of its ring; the number stays. A held key starts the next round when the last is over. None with Reduce motion |
| Volume | The speaker's waves fade in and out one by one (180 ms) and the cross of a muted one is drawn (240 ms) (`VolumeIcon`) |
| Player status (loading, buffering) | Waits 350 ms, so short seeks don't flash it, then fades up over 160 ms settling from 96 %; leaves in 100 ms |
| Seek bar | Grows on hover in 110 ms (ease-out). After a click the fill and thumb glide to the spot in 140 ms; the thumb stays there while the video catches up. A drag follows the pointer, and so do the times at both ends. The hover readout fades up and rises 4 px (120 ms), out in 80 ms |
| Play / pause | The two glyphs cross-fade and scale (0.6 to 1) in 220 ms |
| Player menus, sheets, error panel | The whole frame fades in 160 to 200 ms while rising 8 to 10 px (out quint), and sinks back out in 140 ms (ease-in). The bottom controls fade out in 140 ms as the error panel arrives, and a dim fades over the picture (200 ms in, 140 ms out). Menu rows change fill in 110 ms; the selection check pops from 60 % (220 ms out quint) |
| Playback settings pages | The frame's height eases to the new page (200 ms, out quint); the rows change at once. The switch and the checks move as everywhere |
| Ambient light | Fades in over 400 ms |
| Episode to episode | Lights down, then up, inside the player: the last frame dips to black over 180 ms (ease-in) and the new episode comes up over 260 ms (ease-out) once it has loaded, the title and episode line fading out (140 ms) and back in with it. Next, previous and Up next all use it. Reduce motion: a 120 ms fade each way |
| The next episode's name | The title and episode line stand there for 2 seconds from when the new episode comes up, whether the controls are up or not, then fade (240 ms). Without the controls they have a soft shadow in place of the scrim. They don't move while they go, as they would jump. Not after "Watch credits", which stays in the same episode, and not in Watch Together |
| Player HUD | Fades in while dropping 8 px (jumps, above the seek bar, rise 8 px), out after 1.4 s (4 s for an undo offer), leaving faster (140 ms ease-in). The 2× badge stays for the whole hold. A new value while it's up swells it to 104 % and back (180 ms), and it opens or closes around the new words, which have their full width at once. The jump pill glides (240 ms, out quint) when it has to make room for something below it |

## iPhone

- **Player**: landscape only, and laid out like Apple's. At the top left are
  Close and a capsule with how the picture fills the screen and Watch Together,
  at the top right the iPhone's own volume, whose speaker has as many waves as it
  is loud. Play and the 10-second skips are three circles in the middle. At the
  bottom left stands the episode small over the show's name. The timeline is a plain white bar without glass, the
  times beside it, that grows under the
  finger, with a gap where each chapter starts. It moves half as far once the
  finger is 50 points away from it, and a quarter from 100. Under it are capsules with
  words: Up Next, Chapters, Skip Parts, and at the right end one with speed,
  audio and subtitles, and "…" (previous episode, sleep timer, sync, file
  info and, for anime, Songs in a panel at the side). They say what is on: the
  speed stands there as "1.5×", the subtitles' symbol is filled in, and a small
  moon is on the "…" while the sleep timer runs. All of it is there from the
  start, dimmed until the video is, so no button comes in late.
- **The player's glass**: every control is Liquid Glass, each piece coming and
  going by itself (`controlGlass`), since fading a parent flattens it. Panels
  and cards float inside the safe area on darker glass (`cardGlass`), with flat
  buttons on them. The signs of a double tap and of holding at 2× have the
  buttons' glass, slightly darkened (`signGlass`). The player's other notes, which nobody
  taps, have a plain blurred ground.
- **The player's motion**: one tap shows or hides the controls at once; a
  second on the same half skips as far as the skip buttons do (Skip Length in
  Settings) and leaves the picture clear, and each further one adds as much.
  The skip buttons' arrow goes round with every tap. A double tap shows the same
  arrow, larger (`JumpSign`), on the half that was tapped: it goes round once for each
  tap, the seconds add up in it (minutes from ten on, "10m"), and it leaves 700 ms
  after the last one. With Reduce Motion it only fades. Play and pause change in
  110 ms. Subtitles stay where they are when the
  controls come up, which may cover them for that long. The ring that says it
  loads only comes after 350 ms. The controls fade after 3 seconds, but not
  while a menu is open or a finger holds the timeline or the volume. Two
  fingers pulled apart fill the screen, and a tap with both pauses or plays
  and leaves the controls as they are; a light tap is felt. A menu grows out of its buttons' glass
  and goes back into it, unless a panel opens in its place.
- **From one episode to the next**, by itself or picked in the player, only the
  episode and the show's name come up, where the controls have them, with a soft
  shadow in place of their shade. They fade in once the video plays and out after
  2 seconds (250 ms each). Loading, buffering and skipping don't bring the
  controls up, a tap does. They come when something else pauses the episode
  in these seconds or keeps it from starting, and are there from the start with VoiceOver or Switch Control, in Watch Together, and for anything
  opened from a page. Names stay on one line and lose their end, never the
  season and episode number.
- **The way back after a long pull**: a minute or more on the timeline brings
  "Back to 27:15" there for 6 seconds, left of a skip button if there is one,
  or over the Up next card. A second pull meanwhile keeps the first place, and
  one that ends near it takes the button away. It goes before "Go back" from a
  part skipped where the pull ended, and a long pull stops 5 seconds short of
  the end, so that the video isn't over before it can be taken back. The skip
  buttons, double tap and chapters don't bring it.
