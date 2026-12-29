---
paths:
  - "ios/**"
---

# Skills and checkers for the iPhone app

Which one to use for which work is in `AGENTS.md`. This is how to use them here.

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
  materials, also before `docs/DESIGN.md`, `docs/design/` and Impeccable: update those when
  they change what is said there. The black ground, the violet accent and the
  pictures stay Kuragari's own, from `ios/Kuragari/Shared/Theme.swift`. The
  desktop app keeps its own rules.
- Only these parts of Axiom are here. Where they name another `axiom-` skill,
  a checker that isn't in `.claude/agents/`, an `/axiom:` command or a tool
  such as `axsym`, use `swiftui-expert-skill` or leave it out. Never run the
  `sudo` network commands in `axiom-testing`.
- The Axiom agents only read code and find patterns: check each finding in the
  code before fixing it. They aren't in `skills-lock.json`; they are unchanged
  copies from the commit it names for `axiom-design`, so update them together.
