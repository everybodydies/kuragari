---
name: interrupt-ui
description: Check that Kuragari's animations can be interrupted - reverse each one halfway, find the ones that jump, restart, swallow clicks or block the page, and fix the cause, in Slint or SwiftUI. Use after adding or changing an animation, menu, sheet, popup or page change, or when something jumps, flickers or ignores input when used quickly. For choosing motion, easing and duration use impeccable and DESIGN.md.
metadata:
  source: https://github.com/emilkowalski/skills (skills/interrupt-ui, commit 82d613b), adapted to Slint and ui-preview
  license: MIT, see LICENSE
---

# Interrupting UI

**For animations in `ios/`, read [IPHONE.md](IPHONE.md) first.** It replaces the parts below that name Slint or `ui-preview`; the rules, the interruptions to try and the report are the same for both apps.

An animation is interruptible when you can change your mind halfway and it turns around from where it is. People close a menu while it's still opening all the time. Agents never do: they click once, wait, and take a screenshot.

`docs/design/motion.md`, and "Animations" in the screen's own file beside it, are the spec for what each animation should do. This skill checks how it behaves when it is cut short.

## Hard rules

1. **Always animate from where the element is now**, never from where the last animation would have ended.
2. **Never make the person wait for an animation.** Don't disable the control, ignore the click or queue it. The exception is deliberate protection that DESIGN.md records, such as the danger button that ignores clicks for its first 400 ms.
3. **State changes on the click.** The animation shows the state; it never decides it.
4. **Don't remove the animation to fix it**, unless it shouldn't exist. If you think it shouldn't, say so and leave the choice to the person.
5. **Use `ui-preview`**, never a real server or account.

## How Slint behaves

Checked against Slint 1.19:

- `animate x { … }` starts from the property's **current** value when the target changes, so a plain two-state binding is already interruptible. Spring easing also keeps its speed; cubic-bezier starts again from rest.
- A `delay` runs again on every change. An element with a delay sits still for that long when it is reversed.
- `if` creates and destroys its element. There is no leaving animation, and coming back starts from the first frame. So does a row in a `for` when its model is replaced instead of updated in place (`sync_model`, `set_row_data`, `src/reflow.rs`).
- `init => { self.shown = true; }` plays an entrance each time the element is created.
- `PopupWindow` is created on `show()` and gone on `close()`. Its fade-out needs a `closing` flag and a `Timer` that closes it afterwards. That Timer is where most bugs live.
- `animation-tick()` loops ignore state. They can't be reversed; use them only for spinners.

## Workflow

### 1. List them

Find what opens, closes, moves or switches in the UI you changed:

```bash
grep -nE 'animate |states \[|Timer \{|closing|leaving|PopupWindow|init =>|animation-tick' ui/<file>.slint
```

Look at the Rust side too: `Timer::single_shot` in `src/` that finishes or cleans up an animation.

### 2. Interrupt them

Build `ui-preview` once (`cargo build --locked --bin ui-preview`; the packages it needs are listed in `break-ui`, plus `ffmpeg`). `PREVIEW_CLICK="x,y,ms;x,y,ms"` clicks at those times. `PREVIEW_KEYS` presses keys at 600 ms: `down`, `up`, `left`, `right`, `menu`, a letter, or Esc as `$'\x1b'`. To press Esc halfway through an opening, click at about 520 ms.

```bash
mkdir -p /tmp/interrupt
# rec <name> <screen>; set PREVIEW_CLICK, PREVIEW_KEYS… in front of it
rec() {
  timeout 60 xvfb-run -a -s "-screen 0 1440x900x24" bash -c '
    ./target/debug/ui-preview "$1" 1440x900 & p=$!
    ffmpeg -loglevel error -y -f x11grab -framerate 60 -video_size 1440x900 -i "$DISPLAY" -t 8 "$2"
    kill $p' _ "$2" "/tmp/interrupt/$1.mkv"
}
PREVIEW_CLICK="<x>,<y>,3000;<x>,<y>,3080" rec menu library
# when the element changed, in seconds
ffmpeg -loglevel error -i /tmp/interrupt/menu.mkv \
  -vf "crop=<w>:<h>:<x>:<y>,select='gt(scene,0.0003)',metadata=print:file=-" -f null - | grep -o 'pts_time.*'
# the frames from just before that, side by side
ffmpeg -loglevel error -y -ss <seconds> -t 0.6 -i /tmp/interrupt/menu.mkv \
  -vf "crop=<w>:<h>:<x>:<y>,fps=30,scale=220:-1,tile=6x3" -frames:v 1 /tmp/interrupt/strip.png
```

The recording starts about two seconds before the app's own clock, so a click at 3000 shows up near 5 s. Use the change times, not the click times. Without a GPU the frame rate is low, around 20 a second: judge *where* things are, not smoothness.

`SLINT_SLOW_ANIMATIONS=4` makes animations four times slower and jumps easy to see. It does **not** slow a `Timer`, so anything closed by one is cut off early in slow motion. Confirm every finding at full speed.

Try each of these that applies, at about 30 % and 70 % of the duration:

- Close it while it opens, and open it while it closes.
- Toggle it five times in a second. It must end in the state of the last click.
- Go to a third tab, season or page before the second has settled.
- Press Esc halfway. It closes, and the keyboard goes back to the control that opened it.
- Click the page behind it while it closes. The click counts.
- Change its content while it moves: a list that refreshes, an image that arrives.
- Repeat with `PREVIEW_REDUCE_MOTION=1`.

Where the preview can't produce the interruption, read the code, and say that you only read it.

### 3. Fix the cause

| What you see | Usual cause in Slint | Fix |
| --- | --- | --- |
| Jumps to fully open, then closes | Entrance and exit use different properties, so the exit starts from the end of the entrance | One property driven by one state (`shown && !closing`), with the duration chosen by direction |
| Restarts from the first frame | An `if` or a replaced model built the element again | Keep the element and animate its state, or update the model in place |
| Vanishes without its exit | `if` or `popup.close()` ran at once | A `closing` flag, the exit, then removal |
| Closes by itself after a quick reopen | The old `closing` Timer still ran | Clear the flag when opening, and check the state in `triggered` before closing |
| Closes before its fade is over | The Timer and the `animate` use different durations | The same `Theme` token for both |
| Clicks do nothing until it's done | A guard such as `enabled: !closing`, or a scrim that still covers the page | Drop the guard; make the scrim's `TouchArea` `enabled` only while open |
| Waits before turning round | A `delay` that also applies to the way back | A delay only on the way in |
| Ends in the wrong state after quick toggles | A `single_shot` from an earlier click | Compare a generation counter, as `docs/architecture/desktop.md` describes, or restart one stored `Timer` |
| The old content flashes in the new place | State and content change in different frames | Set both in one callback |
| Two clicks count as one, or the wrong item reacts | The item under the pointer moved | Act on the item that was pressed, by id |

Use the durations and easings in `ui/theme.slint` (`Theme.ms`, `Theme.fade`, `Theme.travel`), so Reduce motion keeps working.

### 4. Check again

Repeat step 2 for every fix, at full speed, with and without Reduce motion. If the behaviour in one of those tables changed, update that row. Remove `/tmp/interrupt`.

## Report

| Where | Interrupted by | What happened | Fix (`file:line`) |
| --- | --- | --- | --- |

Then list what you tried that didn't break, what you only read in the code, and what needs a real display to judge.
