# Watch Together

Code: `ui/watch-together.slint`, `src/syncplay.rs`, `ios/Kuragari/Together/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

Watch Together's sheet: groups to join first; Create is primary only when
there are none. The spinner sits on the button pressed (Create or that
group's Join). In the player, Enter on a group asks first ("Join and
switch"); a second Enter joins. In a group, the title is the group's name
beside the two-people mark; members list you first, "(you)", each with
their initial; a big group scrolls so Leave and Done stay in view. L
leaves. Errors are one plain sentence naming the server, with Try again
(or Sign in when the session has ended); a failed list shows only that,
in the list's place, and Refresh steps aside. With groups listed, Enter
in the empty name field moves to the first group rather than creating
one.

### Animations

| What | How |
|---|---|
| Watch Together pill | Widens over 240 ms with its content clipped; the label fades in 120 ms after it starts |

## iPhone

- **Watch Together** is the two people at the top right of Home and in the
  player's bar, filled in while in a group and in the player with how many
  watch. Its sheet has the groups first (a tap joins), then a new one with an
  optional name. In a group it shows what it does and is on, who is there, and
  Leave Group; "Watch" is there once the player was closed. In the player
  everything a finger does is asked of the group, so nothing moves before it
  does for everyone; the timeline stays where it was let go. "Waiting for the
  group…" stands under the button in the middle, and "The group goes on. Press
  Play to catch up." after a call or the sleep timer. There is no Up next card,
  and the speed stays normal. Outside a group the video pauses while the sheet
  covers it, and goes on after.
