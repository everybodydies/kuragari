# Up next and skipping

Code: `ui/player.slint`, `ui/skip-parts.slint`, `src/player/up_next.rs`, `src/player/segments.rs`, `src/player/parts.rs`, `ios/Kuragari/Player/PartsPanel.swift`, `ios/Kuragari/Player/PlayerPanels.swift`, `ios/Kuragari/Browse/Songs.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### Up next

- Up next: still with the countdown bar and "Play now" (Enter). It comes up
  over the last seconds of the episode, as many as "Up next countdown" says,
  and counts down to its end, where the next one starts with nothing in
  between. Pausing or buffering holds it with the video. "Stop after this"
  (Esc) puts the card away, says "Stops when this ends" and leaves the player
  at the end; seeking back out of the last seconds undoes that.
- Up next after the end, only when the episode ended through an automatic
  skip (the way back to the credits), or under an open menu, which hid the
  card: the second button is "Stop watching" (Esc, leaves the player), and
  under a hairline comes the trackers' confirmation for the episode that just
  ended, with the services' logos (`ServiceNotes`)
  in place of their names.
  With "No countdown after the end" on, neither brings it up: the next one
  starts at once, and there is no way back to skipped credits.

- Up next at the credits: when the server marks the credits and "Skip
  credits" is "Show a skip button", the card comes up as they start, in
  the skip button's place (never both), with its countdown; Play now or
  the countdown ends the episode as watched. Its second button reads
  "Watch credits" (Esc): the card goes and the credits play on with no
  skip button, and the usual card follows over the last seconds. Seeking back
  out of the credits takes the card away, and it returns when they start
  again. If the file would end before the countdown, the card for the last
  seconds takes over. "Skip automatically" skips the credits
  and shows the card once the episode has ended; with "Off" it only shows
  over the last seconds. No countdown ("Don't show it"), autoplay off, no
  next episode or a video that plays for a Watch Together group: no card.
- After a special the next unwatched episode comes up. Once all are watched
  there is no card, and the player closes at the end.

### Skipping

- Intros, recaps, credits and previews each have their own Off / Show a skip
  button / Skip automatically. A show can have its own choice for each,
  set on its page.
- Automatic skips can wait first (Settings > Playback > Wait before
  skipping): the skip
  button comes up as "Skip intro in 3 s" and counts down, held while
  buffering, with "Cancel" (Esc or U) beside it. When
  another part was skipped just before (a recap), "Go back" stands left of that
  and has U. Pressing it (Enter) skips at
  once. Pausing cancels too, and so does any jump (timeline, skip buttons, keys,
  chapters), without words of its own: the part it lands in plays. A part that
  is only left counts down again the next time, and nothing counts down during
  a drag. In a Watch Together group only a pause or a jump reaches the
  others' countdowns, so there "Cancel" pauses for everyone and says so. The HUD says "Skip
  cancelled" and the plain button stays; that part isn't skipped by itself
  again in this playback.
- Automatic parts that follow straight on each other, with under 2 seconds in
  between, go together: one countdown ("Skip preview and intro in 3 s"), one
  jump, one "Go back" to before the first. A part with only a button, or one
  that was called off, ends the run. "Cancel" and "Go back" count for all of
  them, and then each has its own button, so that one can still be skipped
  alone. "Skip connected parts together" (Settings > Playback, on at first)
  turns it off.
- Parts to skip (Playback settings): a row each for recap, intro, credits and
  preview says what was found or set. Its page picks the chapter (the one
  playing says "Playing now"), "Always the first chapter" (recap, intro) or
  "Always the last chapter" (credits, preview), or "Mark start and end", with the show's own
  Off / Button / Automatic under it. Marking closes the menu for a panel in the
  middle over the controls, which stay up; the seek bar outlines the range.
  Enter saves, Esc cancels. Near the end playback pauses, so the next episode
  doesn't start over it.
- "Add a part" under the four opens the same page for one of the user's own: a
  name first, which can stay empty, and nothing to do or remove until it has a
  place.
- A part that moves around has a button with its length, "Skip intro · 1:30
  ahead", all through the half of the episode it was marked in, until used. One
  of the user's own can be around the middle, so it has it all through.
- A long name of a part is cut on the skip button, never the seconds or "Go
  back" after it, and what stands beside the button stays in the window.
- "Go back" from a part marked by time asks once, in the button's place: "Is
  the intro somewhere else?" with "Mark it again" and "It moves around". Closing it
  (Esc on the desktop too) means the place is right: it isn't asked again for that
  part of the season until the part is marked again. Without an answer it goes after
  12 s, and may come again in another episode.
- After an automatic skip the button's place says "Skipped intro · Go back"
  (U) for 6 s, longer while paused or under the pointer. Skips in a row that
  weren't joined (a recap, then the intro) are taken back one by one with the same button: it
  names the last one, and once that plays, the one before, with a new 6 s. It
  comes before the next part's button; during its countdown it stands beside
  it instead. A question about where a part is waits until the last one is
  taken back or the offer ends. Right after a countdown Esc
  goes back too, and a click meant for "Skip" does nothing (700 ms). When skipped credits
  end the episode, the Up next card offers "Watch credits" (U) beside "Stop
  watching", which gives way in windows under 640 px. Without an Up next
  countdown there is nothing to offer it on.
- Pausing stops the Up next countdown over the credits or after the end as well: the HUD says "Countdown
  stopped", the bar and seconds go, and the card waits. After the end of an
  episode the next press of play starts the next one. Stopped over the
  credits, a fresh card comes over the last seconds.

### The song

With "Show songs while playing" (Settings > Playback, off at first), a note left of the
skip button says that Kuragari knows the opening or ending that plays:

- It comes and goes with what it stands beside: the skip button, "Skipped intro · Go
  back" or the Up next card. Where there is none of them, it shows for 5 s. For a minute
  after the part it is there with the controls, and `H` works on.
- While a skip counts down it waits, as "Go back" and "Cancel" need the room.
- Under the pointer or with the keys it opens to the left into "Haru · Yorushika". The
  note and the skip button stay where they are. A click does what "Picking a song" says.
- Spotify and YouTube open over the player, so finding a song pauses the episode, but
  never a Watch Together group. Copying the name and opening Songs don't.
- Where the Up next card leaves no room beside it, the note goes over its left corner. In
  a window too low for that it stays away, and `H` works.
- On the timeline, the name takes the chapter's place over the part where it is heard.
- A name that isn't sure, such as with two openings that may be it, isn't shown.

### Animations

| What | How |
|---|---|
| Skip intro | Fades up in 200 ms while rising 12 px (300 ms); after 5 s with the controls hidden it steps back to a quieter ghost (70 %) over 400 ms. A new label cross-fades in place; it leaves in 140 ms. Unused for "Hide skip button after" (5 s at first) it leaves in 240 ms, and from then on comes and goes with the controls. "Cancel" beside a countdown arrives with it and fades out where it is (140 ms) as the button narrows |
| Song | Arrives and leaves as Skip intro, and moves with it in 240 ms. It opens into its name in 240 ms and closes the same way, turning back wherever it is |
| Up next | Fades in and rises 16 px over 420 ms; the still pushes in to 106 % over the countdown (not with Reduce motion) while an accent bar drains along its bottom edge. It fades out in 140 ms with its last words |

## iPhone

- **What the player offers** (skip, go back, the Up next card) sits at the right
  over the timeline's place, across from the title, and goes down to the edge
  without the controls (220 ms, with them). With subtitles on, the buttons stop
  just above two lines of them, never higher than with the controls; the cards
  don't (`OfferPlace`). A skip button nobody taps fades
  after 5 seconds, or as Settings say, and then comes and goes with the
  controls. A countdown never does, nor anything with VoiceOver or Switch
  Control on. The card counts down as
  set in Settings, and waits while the controls show, the video is paused, or
  VoiceOver is on. It comes over the credits, or once the episode is over. With
  "No Countdown After the End" on, it comes over the last seconds instead, with
  "Stop After This", and counts what is left of the video; at the end the next
  one starts at once, but for VoiceOver and Switch Control, where the card
  waits. What is skipped by itself and can be taken back goes by the
  same rules as on the desktop: pausing or jumping elsewhere calls off a skip that counts down, and
  its button stays. The Up next list and the file info slide in from the right, and sync sits at
  the top, clear of the subtitles; both take the controls' place.
- **The song's note** opens with a tap, picks the song with the next one and closes after
  5 s or with the controls. While it says the name, the title makes room. Beside the Up
  Next card it stands at the top, clear of the subtitles, and with the controls at the
  foot, clear of the play button. While the timeline is dragged, the time and the name
  stand under the picture without a bubble, a song with the note before it.
- **Parts to skip** under the timeline ("Skip Parts") slides in from the right like
  Up next: the four parts, the user's own and "Add a Part", then a page for each
  with its chapters, and marking by hand. While a part is marked the picture moves beside the panel, with the
  timeline and the play buttons under and over it, a tap beside the panel does
  nothing, and nothing is skipped. A part that moves around gets the skip
  button with how far it jumps, "Skip recap · 1:30 ahead".
