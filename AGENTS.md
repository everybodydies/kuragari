# Working on Kuragari

Rules for coding agents. [CONTRIBUTING.md](docs/CONTRIBUTING.md) has the
ones for everyone, and they apply here too. "The owner" is the maintainer of this
repository, not whoever is running you.

- GitHub runs checks and nightly test builds by itself. Start others only when the owner asks.
- After changing Swift code in `ios/`, `scripts/ios-test.sh` has to pass before the merge:
  on a Mac, or as the check "iPhone tests" of the pull request.
- Don't read or translate code from GPL clients such as plezy (see "Licence
  rule" in `docs/ARCHITECTURE.md`).

## Where things are, and what to read

Read the one file that fits the change. `docs/DESIGN.md` and `docs/ARCHITECTURE.md` are
short: they have the rules for everything and say what is in which file of
`docs/design/` and `docs/architecture/`.

| Where | What | Read before changing it |
|---|---|---|
| `ui/` | The desktop screens, in Slint. `ui/state.slint` is all that Rust and the screens share | `docs/DESIGN.md`, and the screen's file in `docs/design/`. If something moves, `docs/design/motion.md` |
| `src/` | The desktop app: fills the screens and plays video with mpv | `docs/architecture/desktop.md`, and the subject's file beside it |
| `ios/` | The iPhone app, in SwiftUI | `docs/DESIGN.md`, "iPhone" in the screen's file in `docs/design/`, `docs/architecture/iphone.md` and `.claude/rules/ios.md` |
| `crates/core/` | What both apps do alike: downloads, tracking, skipping | The subject's file in `docs/architecture/` |
| `crates/ffi/` | The same for Swift, called by the iPhone app | `docs/architecture/iphone.md` |
| The other `crates/` | One service or job each, such as `jellyfin`, `seerr`, `trackers` or `store` | The file that `docs/ARCHITECTURE.md` names for the crate |

Before any change to Rust code, also read "Conventions" in `docs/ARCHITECTURE.md`. Before a
new screen or a redesign, read `docs/PRODUCT.md`, for the iPhone also `ios/PRODUCT.md`.
What a Rust file does stands at its top.

## Build and test

| What | Command |
|---|---|
| Run the desktop app | `cargo run --release` (needs libmpv, see `docs/DEVELOPMENT.md`) |
| Look at a screen with made-up data | `cargo run --bin ui-preview -- home` |
| Get a picture of one iPhone screen with made-up data, on a Mac | "See one iPhone screen as a picture" in `docs/DEVELOPMENT.md` |
| Test all Rust code | `cargo test --workspace` |
| Test one crate, much faster | `cargo test -p kuragari-core`, by the name in its `Cargo.toml` |
| Build the Rust code for the iPhone app, on a Mac | `scripts/ios-rust.sh`, again after each change in Rust, then open `ios/Kuragari.xcodeproj` |
| Test the iPhone app, on a Mac. Or tap through it for pictures and recordings, also without one | `scripts/ios-test.sh`. `scripts/ios-tour.py` or the workflow `iphone-tour` (`docs/DEVELOPMENT.md`) |
| Check that the docs fit the code, before each commit | `scripts/docs-check.py`: fix what is wrong, and read what it says to look at |
| Check that both apps name, order and mark things alike, before each commit | `cargo test -p kuragari-alike` |

Building the screens (`crates/ui`, so also the desktop app and `ui-preview`) takes about
8.5 GB of memory. Never add `--lib` to `cargo test`: it builds them twice.
`docs/DEVELOPMENT.md` has the rest: a test server, the preview screens and the debug
switches.

## Branches, commits and pull requests

- Name a branch after the task, such as `feature/hidden-titles`, not after the agent.
- Review the changed code before you commit, and fix what you find.
- Open a pull request and never merge it yourself: the maintainer decides what goes
  in.
- Write commit messages and pull request titles as below. Pull requests are squash
  merged, so the title becomes the commit on `main`: it matters most.
- Say in the pull request that an agent helped, what was tested and on what, and
  what couldn't be tried.
- Leave links to your chats or sessions, private names and paths of your computer
  out of code, docs, commits and pull requests. `scripts/private-links.py` stops a
  commit with such a link; read a pull request's text again yourself.

### Commit messages

They follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):
`type(scope): description`, such as `feat(ios): hide titles from Home` or
`fix(desktop): keep the skip button on screen`.

| Type | For |
|---|---|
| `feat` | something new that people can do |
| `fix` | something that went wrong and now works |
| `perf` | the same, but faster or with less memory or battery |
| `refactor` | code that is built differently and does the same |
| `style` | formatting of the code only, not how the app looks |
| `test` | tests only |
| `docs` | documents only |
| `build` | dependencies, packaging and build scripts |
| `ci` | GitHub workflows |
| `chore` | anything else that isn't in the app |

- The scope is `desktop` (`src/`, `ui/`, `crates/ui`), `ios` (`ios/`, `crates/ffi`)
  or `core` (the other crates). Go by who notices the change: a feature that both
  apps get has no scope, and neither has a change to everything.
- The description says what the change does, starts with a verb in lower case, such
  as "add" or "keep", and has no full stop. Keep the whole line under 72
  characters. Why it was needed goes in the body, after an empty line.
- When people lose something or have to do something after updating, put a `!`
  before the colon and say what in a last paragraph that starts with
  `BREAKING CHANGE: `. The owner still decides the version number.

## Two apps

For every new feature or fix, check whether it fits the other app too (desktop
and iPhone). Build it there as well, or note that it doesn't fit. Update
`docs/BOTH-APPS.md` with every change to a feature.

Every finished change that people notice adds its own line to `CHANGELOG.md`, in
the same pull request. How, and until when none are needed, is in "Versions and
change notes" in `docs/DEVELOPMENT.md`. Never raise the version or make a release
unless the owner asks for one.

Before you add or change a menu entry, swipe, hold action, button or key for a
title, an episode, a download or a request, read `docs/ACTIONS.md`: it says
what every place in both apps offers. Add it at each similar place, or write
there why it doesn't fit, and update it in the same pull request.

## Keep the docs tidy

- Change a document in the same pull request as the code it describes. If it is still
  right, leave it alone.
- Write each fact in one place and link to it from the others. Search the docs for it
  before you add it, and correct the sentence that is there instead of adding another.
- Say how it is now, not how it came to be. Leave out what the code says itself.
- Keep a document under 20,000 characters (only `docs/BOTH-APPS.md` is longer) and this
  file under 200 lines. Past that, split it by topic.
- A file in `docs/design/` or `docs/architecture/` starts with its code. Keep that right.
- When you add, rename or move a document, correct the tables in this file,
  `docs/DESIGN.md` and `docs/ARCHITECTURE.md`, and every link to it.

| What is new | Goes in |
|---|---|
| A rule for every screen, such as where a button goes | `docs/DESIGN.md`, "One name, one icon, one part" |
| How one screen looks and moves | Its file in `docs/design/`, under "Desktop" or "iPhone" |
| What one code file does | The top of that file |
| How several parts work together, or why it is so | The subject's file in `docs/architecture/` |
| What must hold when two features meet, after they got in each other's way | A test named after both. Only if none can check it, a sentence in the subject's file |
| A decision about the whole app, or a rule for all code | `docs/ARCHITECTURE.md` |
| Which app has a feature | `docs/BOTH-APPS.md` |
| What a menu, swipe or button offers | `docs/ACTIONS.md`; a key also in `docs/KEYS.md` |
| How to build or test | `docs/DEVELOPMENT.md` |
| How to release | `docs/RELEASING.md` |
| A screen or switch of `ui-preview` | The top of `src/bin/ui-preview.rs` |
| Help for people who use the app | `docs/USER-GUIDE.md`: what they want to do, then the steps, each checked against the code |

## Shared parts first

Before you build a control, card, menu, sheet or animation, look for one that
already does it, in `ui/components.slint` first, then the rest of `ui/`. If it
almost fits, add what's missing to it. Don't copy it.

Colours, spacing, corner sizes, animation times and curves come from
`ui/theme.slint`. `cargo test` fails when a `.slint` file adds its own
(`src/own_values.rs`), and says what to use. A line that must differ ends with
`// own value: <why>`. `ui/own-values.txt` counts the ones from before: never
raise a number there, and after replacing some, lower them with
`OWN_VALUES=lower cargo test --bin kuragari own_values`.

## Which skill for which work

The project's skills are in `.claude/skills/`. If your agent doesn't load them by
itself, read the `SKILL.md` in the skill's folder. Names with a slash, such as
`/code-review`, are commands of Claude Code: with another agent, do the same
check your own way. Use the skills that match the work without being asked. They
add to each other; none replaces Impeccable or `/code-review`.

| Work | Use, in this order |
|---|---|
| New screen or redesign | `impeccable` to design and build, `break-ui` if it shows data, `interrupt-ui` if anything moves, then Impeccable's critique, last `consistency-check` for one change |
| Small visible change | `docs/DESIGN.md` and a look at the screen, `break-ui` if text or data changed, `interrupt-ui` if anything moves, `consistency-check` for one change |
| Animation only | `impeccable` (animate) for what should move, `interrupt-ui` for how it holds up |
| Bug or slowness | `diagnosing-bugs` unless the cause is already proven, then the row for the code you change |
| SwiftUI code in `ios/` | `swiftui-expert-skill` for the code, together with the row that fits the change |
| How a screen in `ios/` looks | `axiom-design` first, for Apple's design rules and Liquid Glass, then the row for the change |
| Swift tests | `axiom-testing`, and how the ones in `ios/KuragariTests` work (`docs/DEVELOPMENT.md`, Testing). What is in `crates/ffi` or below is tested in Rust |
| Rust logic | `rust-testing` for its tests |
| Sign-in, passwords and tokens, importing files, download paths | `/security-review` as well |
| After a large change | `/simplify`, then the tests again |
| Any code change, before the commit | `/code-review` on the changed code, and fix what it finds |

Only when the owner asks:

| Work | Use |
|---|---|
| Restructuring code, or finding what to restructure | `improve-codebase-architecture`: read its `SKILL.md`, the Skill tool can't start it. Its helpers `codebase-design`, `domain-modeling` and `grilling` are only used through it |
| Finding bugs nobody reported yet, in one area or in the newest changes | `bug-hunt` |
| Checking whether a version can go out | `release-check`. It starts no GitHub build and releases nothing |
| Checking a whole app for consistency, or a list of suggestions to pick from | `consistency-check` |
| Checking the iPhone app for one thing | the Axiom agent that fits: `liquid-glass-auditor`, `swiftui-performance-analyzer`, `concurrency-auditor`, `energy-auditor`, `accessibility-auditor` |

- Skills from plugins that do the same work as one here (debugging, testing,
  documentation, frontend design, pull request review) aren't needed. The code
  review meant here is the built-in `/code-review`.
- Before using a skill or checker for `ios/`, read `.claude/rules/ios.md`: where they are
  wrong or don't fit here. Claude Code loads it by itself with the first file in `ios/`.
- When skills disagree (for how the iPhone app looks, see `.claude/rules/ios.md`):
  the owner's words, then `docs/DESIGN.md`, `docs/ARCHITECTURE.md` and the files they name, then
  Impeccable for how it looks and moves, then the other skills.
- `improve-codebase-architecture` changes nothing until the owner has picked one of its
  proposals. Decisions and their reasons go in `docs/ARCHITECTURE.md`, not in `docs/adr/`.
- The skills may find problems that were there before. Fix what is in the code
  you're changing, and report the rest instead of widening the change.
- In the pull request, say which checks you ran and what they found.

`break-ui`, `interrupt-ui`, `rust-testing` and `diagnosing-bugs` are adapted
to this repo, so they aren't in `skills-lock.json`: updating them from their
source would undo that. Each names its source and commit at the top.
