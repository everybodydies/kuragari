# Breaking UI on the iPhone

What differs from [SKILL.md](SKILL.md) for a screen in `ios/`. Steps 1, 5 and 6, "Then use it" in step 3 and [CATALOG.md](CATALOG.md) apply as they are.

## Where the worst case goes

The mock data is `ios/Kuragari/Demo`, a made-up server in debug builds. It stands in for the whole Rust side, so the screens can't tell. Launch arguments:

| Argument | Shows |
| --- | --- |
| `-demo` | A usual library, for comparison |
| `-demo worst` | The hardest names and numbers, and missing pictures |
| `-demo empty`, `-demo offline`, `-demo slow` | Nothing there, no server, answers after a minute |
| `-demo-code`, `-demo-own`, `-demo-offer`, `-demo-downloads` | With one of the above: signing in to Simkl, no apps or Seerr set up, a rating asked for, downloads moving on |

If the screen shows a field that `worst` leaves tame, add the hard value there, for that kind only. Labels are made in Rust (`crates/ffi`, `crates/core`): the demo only types them out, so check a wrong plural there.

## Render it

This needs a Mac with Xcode. Without one, read the code against the table below, mark every finding as inferred, and say in the pull request that the screen wasn't seen.

```bash
mkdir -p /tmp/break
U=<id from: xcrun simctl list devices>
bash scripts/ios-rust.sh        # Rust first, again after each change to it
xcodebuild -project ios/Kuragari.xcodeproj -scheme Kuragari -configuration Debug \
  -destination 'generic/platform=iOS Simulator' -derivedDataPath ios/build \
  CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= PROVISIONING_PROFILE_SPECIFIER= build
xcrun simctl boot $U
xcrun simctl install $U ios/build/Build/Products/Debug-iphonesimulator/Kuragari.app
xcrun simctl launch --terminate-running-process $U io.github.everybodydies.kuragari -demo worst
xcrun simctl io $U screenshot /tmp/break/page.png

xcrun simctl ui $U content_size                                       # note this value first
xcrun simctl ui $U content_size accessibility-extra-extra-extra-large
xcrun simctl ui $U increase_contrast enabled                          # or disabled
```

- `simctl` can't touch the screen. To reach a page or a menu, write a small UI test outside the repo that taps and takes the screenshot. After scrolling, let it wait about 1.4 s before it taps, and tap by position where a name fits more than one thing ("Set" also finds "Settings").
- With a menu open, the first tap only closes it.
- Text size, contrast and Reduce Motion stay on after the app closes. Put them back.
- Two worktrees that share a cargo target can end up with an old Rust library. Don't run two Rust builds at once, and touch the Rust sources if a change doesn't show.
- The Mac's disk ignores upper and lower case: `Home.png` overwrites `home.png`.
- The demo has no videos, and its seasons share the same episode ids. A fault that comes from that isn't one in the app.
- The list of elements a UI test sees proves nothing about what VoiceOver reads out.

Take each state at:

- a usual iPhone (393 pt wide) and the smallest, iPhone SE (375 pt wide and only 667 pt high);
- the default text size and the largest accessibility size;
- upright, and sideways if the screen turns;
- every card size, and with Hide spoilers on, if it shows cards or stills;
- iOS 18 as well if the code has an `#available` fallback, when that simulator is installed.

## Find the breaks

| What you see | Usual cause in SwiftUI | Fix |
| --- | --- | --- |
| Text cut to a few letters | `lineLimit(1)` in a row that also holds fixed parts | Let it wrap, or give it `layoutPriority(1)` |
| Text cut off at the largest size only | A fixed `height` around text | `minHeight`, so it can grow |
| A row that no longer fits at the largest size | An `HStack` with text on both sides | `ViewThatFits`, or a `VStack` for `dynamicTypeSize.isAccessibilitySize` |
| An icon touches its text at the largest size | Fixed `spacing` or frame beside text that grows | `@ScaledMetric` |
| A button or badge is squeezed | It gave way instead of the text | `fixedSize()` on it |
| The page is wider than the screen | One child with a fixed or ideal width | Find that child; don't clip the page |
| The end of a page hides behind a bar or message | An overlay that takes no room | `safeAreaBar` from iOS 26 and `safeAreaInset` before it, or room at the end (`Theme.pageEnd`) |
| Content under the bar or the Dynamic Island sideways | `ignoresSafeArea` on content, not only on its ground | Only the ground or picture ignores it |
| The page moves when an answer comes late | Nothing keeps the place | Keep the room, or let it come in below what is being read |
| A row shows another title's picture or state | Identity by position in a list that changes | A stable id. A person can be in a cast list twice, so check that an id is unique |
| Scrolling a long list stutters | A `VStack` or `HStack` of everything | A `Lazy` stack or grid |

Titles, subtitles and their spoiler-free versions are separate fields: check both.
