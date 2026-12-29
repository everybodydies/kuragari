# Working on Kuragari

Rules for coding agents. [CONTRIBUTING.md](docs/CONTRIBUTING.md) has the
ones for everyone, and they apply here too. "The owner" is the maintainer of this
repository, not whoever is running you.

Read `docs/ARCHITECTURE.md` before changing Rust code, and `docs/PRODUCT.md` and
`docs/DESIGN.md` before changing the UI.

- GitHub builds run only when the owner asks for one.
- After changing Swift code in `ios/`, `scripts/ios-test.sh` has to pass on a Mac
  before the merge. Without a Mac, say in the pull request that it wasn't run.
- Don't read or translate code from GPL clients such as plezy (see "Licence
  rule" in `docs/ARCHITECTURE.md`).

## Build and test

| What | Command |
|---|---|
| Run the desktop app | `cargo run --release` (needs libmpv, see `docs/DEVELOPMENT.md`) |
| Look at a screen with made-up data | `cargo run --bin ui-preview -- home` |
| Get a picture of one iPhone screen with made-up data, on a Mac | "See one iPhone screen as a picture" in `docs/DEVELOPMENT.md` |
| Test all Rust code | `cargo test --workspace` |
| Build the Rust code for the iPhone app, on a Mac | `scripts/ios-rust.sh`, again after each change in Rust, then open `ios/Kuragari.xcodeproj` |
| Test the iPhone app, on a Mac | `scripts/ios-test.sh` |

`docs/DEVELOPMENT.md` has the rest: a test server, the other preview screens and
the debug switches.

## Branches, commits and pull requests

- Name a branch after the task, such as `feature/hidden-titles` or
  `fix/skip-button`, not after the agent.
- Review the changed code before you commit, and fix what you find.
- Open a pull request and never merge it yourself: the maintainer decides what goes
  in.
- Write commit messages and pull request titles as below. Pull requests are squash
  merged, so the title becomes the commit on `main`: it matters most.
- Say in the pull request that an agent helped, what was tested and on what, and
  what couldn't be tried.
- Leave links to your chats or sessions, private names and paths of your computer
  out of code, docs, commits and pull requests.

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
| New screen or redesign | `impeccable` to design and build, `break-ui` if it shows data, `interrupt-ui` if anything moves, then Impeccable's critique |
| Small visible change | `docs/DESIGN.md` and a look at the screen, `break-ui` if text or data changed, `interrupt-ui` if anything moves |
| Animation only | `impeccable` (animate) for what should move, `interrupt-ui` for how it holds up |
| Bug or slowness | `diagnosing-bugs` unless the cause is already proven, then the row for the code you change |
| SwiftUI code in `ios/` | `swiftui-expert-skill` for the code, together with the row that fits the change |
| How a screen in `ios/` looks | `axiom-design` first, for Apple's design rules and Liquid Glass, then the row for the change |
| Swift tests | `axiom-testing`, and how the ones in `ios/KuragariTests` work (`docs/ARCHITECTURE.md`, Testing). What is in `crates/ffi` or below is tested in Rust |
| Rust logic | `rust-testing` for its tests |
| Sign-in, passwords and tokens, importing files, download paths | `/security-review` as well |
| After a large change | `/simplify`, then the tests again |
| Any code change, before the commit | `/code-review` on the changed code, and fix what it finds |

Only when the owner asks:

| Work | Use |
|---|---|
| Restructuring code, or finding what to restructure | `improve-codebase-architecture`, by reading its `SKILL.md`. Its helpers `codebase-design`, `domain-modeling` and `grilling` are only used through it |
| Checking the iPhone app for one thing | the Axiom agent that fits: `liquid-glass-auditor`, `swiftui-performance-analyzer`, `concurrency-auditor`, `energy-auditor`, `accessibility-auditor` |

- Skills from plugins that do the same work as one here (debugging, testing,
  documentation, frontend design, pull request review) aren't needed. The code
  review meant here is the built-in `/code-review`.
- When skills disagree (for how the iPhone app looks, see `axiom-design` below):
  the owner's words, then `docs/DESIGN.md` and `docs/ARCHITECTURE.md`, then
  Impeccable for how it looks and moves, then the other skills.
- `swiftui-expert-skill`: read its `SKILL.md`, then only the references that
  match the change. Its RocketTrace and RocketSim recommendations are for the
  author's own apps: leave them out. Its trace scripts need a Mac with Xcode.
  The app runs on iOS 18 and later, so newer APIs need `#available` and a
  fallback. It is wrong or too strict in three places: `@Animatable` works
  before iOS 26 (only `AnimatableValues` needs it), an `@Observable` model
  does skip a value equal to the old one if its type is `Equatable`, and
  passing a whole `@Observable` model to a view is fine.
- Apple's own skills come with Xcode 27 (`xcrun agent skills export`). Xcode's
  agreement speaks against sharing or changing them, so never copy them into
  the repo, not shortened either. On a Mac, export them to a folder outside it
  and read `xctrace` for finding lag, or `swiftui-specialist`'s `dataflow.md`
  for needless redraws.
- `axiom-design` says what Apple recommends, `swiftui-expert-skill` how to write
  it. Read `SKILL.md` in `axiom-design`, then only its files that match the
  change. On the iPhone, Apple's rules come first for layout, controls and
  materials, also before `docs/DESIGN.md` and Impeccable: update `docs/DESIGN.md` when
  they change what it says. The black ground, the violet accent and the
  pictures stay Kuragari's own, from `ios/Kuragari/Shared/Theme.swift`. The
  desktop app keeps its own rules.
- Only these parts of Axiom are here. Where they name another `axiom-` skill,
  a checker that isn't in `.claude/agents/`, an `/axiom:` command or a tool
  such as `axsym`, use `swiftui-expert-skill` or leave it out. Never run the
  `sudo` network commands in `axiom-testing`.
- The Axiom agents only read code and find patterns: check each finding in the
  code before fixing it. They aren't in `skills-lock.json`; they are unchanged
  copies from the commit it names for `axiom-design`, so update them together.
- `improve-codebase-architecture` can't be started with the Skill tool: read its
  `SKILL.md` and follow it. It changes nothing until the owner has picked one
  of its proposals. Decisions and their reasons are in `docs/ARCHITECTURE.md`,
  so record new ones there and not in `docs/adr/`.
- The user guide is made of how-tos: what the person wants to do, then the
  steps. Check every instruction against the code.
- The skills may find problems that were there before. Fix what is in the code
  you're changing, and report the rest instead of widening the change.
- In the pull request, say which checks you ran and what they found.

`break-ui`, `interrupt-ui`, `rust-testing` and `diagnosing-bugs` are adapted
to this repo, so they aren't in `skills-lock.json`: updating them from their
source would undo that. Each names its source and commit at the top.
