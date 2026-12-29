# Interrupting UI on the iPhone

What differs from [SKILL.md](SKILL.md) for `ios/`. The hard rules and the report apply as they are. The motion to expect is in `docs/design/motion.md` and the screen's own file beside it, under "iPhone"; the times are `Theme.appear`, `Theme.move` and `Theme.press` in `ios/Kuragari/Shared/Theme.swift`.

## How SwiftUI behaves

- `withAnimation` and `.animation(_:value:)` go on from what is on screen when the state changes again. An animation driven by one state is already interruptible.
- A change of `.id`, or an `if` that swaps two views, makes a new view: it starts from its first frame and loses its `@State`.
- Pushes, sheets, menus and the zoom from a card are the system's and turn round by themselves. What breaks is our code around them: a page can appear and disappear again when a swipe back is let go halfway, which starts `.onAppear` and `.task` anew.
- A sheet, alert or dialog asked for while another is still closing may not come up.
- `Task.sleep` before a change of state is the counterpart of Slint's `Timer`: it still fires after the person has changed their mind.

## List them

```bash
grep -nE 'withAnimation|\.animation\(|\.transition\(|Task\.sleep|\.sheet\(|\.alert\(|navigationTransition|DragGesture|\.id\(|\.disabled\(|allowsHitTesting' ios/Kuragari/<file>.swift
```

## Interrupt them

This needs a Mac with Xcode; how to build and start the demo is in `break-ui`'s `IPHONE.md`. Without a Mac, read the code and say that you only read it.

```bash
mkdir -p /tmp/interrupt/frames
xcrun simctl io $U recordVideo --codec h264 --force /tmp/interrupt/clip.mov   # stop with Ctrl+C, never kill -9
ffmpeg -nostdin -ss <from> -to <to> -i /tmp/interrupt/clip.mov -vf scale=400:-1 -fps_mode passthrough /tmp/interrupt/frames/f_%03d.png
# Reduce Motion, true or false; start the app again after it, and put it back at the end
xcrun simctl spawn $U defaults write com.apple.Accessibility ReduceMotionEnabled -bool true
```

- Taps and swipes by hand in the Simulator, or from a small UI test outside the repo. XCTest normally waits until nothing moves, so it never catches an animation halfway, and hangs on a page that keeps moving. A plain UI test therefore only shows where quick taps end up; for halfway, tap by hand or switch that waiting off.
- The recording only gets a frame when something changes. Judge where things are, and never measure a duration by counting frames.

Besides what SKILL.md lists, try:

- Swipe back halfway and let go; pull a sheet down halfway and let go.
- Tap a card twice, and tap another while the first still opens.
- Close a panel or sheet while it opens, and open it again while it closes.
- Scroll while a row, a message or a late answer comes in.
- Leave the app halfway and come back.
- In the player: a double tap where a button is about to appear, and a tap while the controls fade.
- Repeat with Reduce Motion on.

## Fix the cause

| What you see | Usual cause in SwiftUI | Fix |
| --- | --- | --- |
| Closes by itself after a quick reopen | An old `Task.sleep` still ran | Keep the task and cancel it, or compare an id before acting, as `Shared/Toast.swift` does |
| Restarts from the first frame | `.id` changed, or `if` swapped the view | One view whose state changes |
| Vanishes without its exit | Removed outside an animation, or the `.transition` isn't on the view that goes | `withAnimation` around the change, `.transition` on the outermost view of the `if` |
| A tap does nothing until it's done | `.disabled` or `allowsHitTesting(false)` for the time of the animation, or a clear layer still on top | Drop the guard; let only a visible layer take taps |
| A tap answers late | A single tap that waits to see if it becomes a double tap | Act on the first tap and let the second one add to it |
| The second tap of two presses a new button | A button came up under the finger | Ignore it for the length of a double tap, only there |
| The old answer shows under the new choice | Two loads ended in the wrong order | `Task.isCancelled` after each `await`, or check that the choice is still the same |
| A list jumps when it loads again | Rows are replaced instead of changed | Stable ids, and change the rows that differ |
| Still glides with Reduce Motion | An animation of its own | `Theme.move`, or `reduceMotion ? nil : …` for something that only travels |
