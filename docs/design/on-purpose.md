# Different on purpose

Code: `ui/components.slint`, `ios/Kuragari/Downloads/DownloadPosters.swift`, `crates/core/src/downloads/files.rs`

What looks like a mistake between two places, and isn't. Whoever checks the app for
consistency reads this first and leaves these out.

A line goes in here when somebody could "correct" it, and when it isn't settled in a
better place already: a menu entry, swipe or key that one place lacks stands in
[ACTIONS.md](../ACTIONS.md) ("No", and why), a feature that one app lacks in
[BOTH-APPS.md](../BOTH-APPS.md), and an exception to a rule for every screen beside that
rule in [DESIGN.md](../DESIGN.md). Say what differs, where, and why. When a line stops being
true or the owner changes their mind, take it out in the same pull request.

## In both apps

| What differs | Why |
|---|---|
| What has episodes is a series, but Kuragari's own folder for downloads is called "Shows" | Media servers know that name, and a new one would lose track of the files that are there |
| Seerr's row on Home is "Coming Soon", the one on Discover "Coming soon" | Rows on Home have Jellyfin's Title Case (`TWO_WAYS` in `crates/alike/src/words.rs`) |

## Desktop

| What differs | Why |
|---|---|
| Titles that aren't in the library are dark in a movie collection, and bright on every other page | In a collection they stand between movies that are there. Elsewhere a heading or a pill says it |
| The rating window has both "Clear score" and "Remove rating" | The first empties the field, the second takes the rating off the services |
| The links in Settings that reset something are grey | The owner looked at them and left them |
| F5 does nothing on sign-in, Search, Settings and in the player | `NOTHING_TO_RELOAD` in `crates/alike/src/buttons.rs` says why for each |

## iPhone

| What differs | Why |
|---|---|
| In Downloads a movie's poster opens its page, and its row in the list plays | The row has a play sign, the poster hasn't |

## Desktop against iPhone

| What differs | Why |
|---|---|
| The iPhone asks before a title you started is marked as unwatched, the desktop doesn't | The owner looked at it and left it |
| Buttons, headings and menus are "Clear filters" on the desktop and "Clear Filters" on the iPhone | iOS writes them in Title Case |
| Ten settings have shorter names on the iPhone, such as "Countdown" for "Up next countdown" | Most stand under a heading there. `OTHER_NAME` in `crates/alike/src/names.rs` has them all |
| "Clicking an episode" on the desktop is "Tap on an Episode" on the iPhone | A mouse clicks, a finger taps |
| Cancel stands elsewhere in the iPhone's questions | iOS places it |
