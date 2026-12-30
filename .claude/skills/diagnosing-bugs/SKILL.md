---
name: diagnosing-bugs
description: Diagnosis loop for Kuragari bugs and performance regressions - reproduce first, then find the cause, then fix. Use when something is reported as broken, wrong, flickering, crashing, failing or slow, before changing any code.
metadata:
  source: https://github.com/mattpocock/skills (skills/engineering/diagnosing-bugs, commit 6634aff), adapted to this repo
  license: MIT, see LICENSE
---

# Diagnosing Bugs

A discipline for hard bugs. Skip phases only when explicitly justified.

When exploring the codebase, read `docs/ARCHITECTURE.md` first, then the file it names for the subject; for the desktop app also the threading model and the generation counters in `docs/architecture/desktop.md`.

## Redact

This skill has you show commands, outputs and captured artifacts. **Redact every secret first**: write `<REDACTED>` in its place. Build loops against env vars, so the credential stays in the environment rather than in what you show. Captured artifacts carry credentials: Jellyfin stream URLs contain `ApiKey`, and requests carry tokens and Seerr's `X-Api-Key`. Quote only the lines that carry the signal.

If the redacted output is not enough to diagnose the bug, say so and ask the user.

## Phase 1: Build a feedback loop

**This is the skill.** Everything else is mechanical. If you have a **tight** pass/fail signal for the bug (one that goes red on _this_ bug), you will find the cause; bisection, hypothesis-testing, and instrumentation all just consume it. If you don't have one, no amount of staring at code will save you.

Spend disproportionate effort here. If one way doesn't reach the bug, try the next.

### Ways to construct one, in roughly this order

1. **Failing test** at whatever seam reaches the bug: a unit test in the module, or a `wiremock` test in `crates/*/tests` with the server response that triggers it.
2. **`ui-preview`** for anything visible: `cargo run --bin ui-preview -- <screen> <WIDTHxHEIGHT>` for a look, and `.claude/skills/break-ui/drive.sh <screen> <WIDTHxHEIGHT> <step>…` to click, type, take pictures and record without a display. The `PREVIEW_…` variables (top of `src/bin/ui-preview.rs`) set the state. For flicker and jumps, look at frames as in the `interrupt-ui` skill; one screenshot won't show them.
3. **Local Jellyfin**: `scripts/dev-jellyfin.sh`, then the tests named `*live*.rs` in `crates/*/tests`. It needs Docker.
4. **Test tracker API**: `KURAGARI_SIMKL_API` and `KURAGARI_ANILIST_API` point the app at a stand-in server. They change only the address: the app still opens the usual profile, and would send its waiting updates to the stand-in and mark them done. So also give it an empty profile (on Linux, `XDG_DATA_HOME` and `XDG_CACHE_HOME` set to temporary folders) and test sign-ins, because the keychain is shared. Never do this on a computer where the person uses Kuragari, and never reproduce a bug against their real accounts or server.
5. **Replay a captured response.** Save the JSON to a fixture, with secrets removed, and run it through the code path alone.
6. **Throwaway harness.** The smallest piece that exercises the bug: one crate, a temporary SQLite store, no window.
7. **Property / fuzz loop.** If the bug is "sometimes wrong output", run 1,000 random inputs and look for the failure (see the `rust-testing` skill).
8. **Bisection harness.** If the bug appeared between two known commits, automate "build, check, repeat" for `git bisect run`. The app takes minutes to compile, so bisect with a single crate's test when you can.
9. **Differential loop.** Run the same input through the old and new version, or two settings, and compare.
10. **Ask the person to run it.** Last resort, for what this machine can't show: a real GPU, Windows, macOS, audio, their own library. Send one message with numbered steps, the exact command, and what to paste back.

### Tighten the loop

Treat the loop as a product. Once you have _a_ loop, **tighten** it:

- Can I make it faster? (Test one crate, `cargo test -p <crate> <name>`; reuse a built `ui-preview`.)
- Can I make the signal sharper? (Assert on the specific symptom, not "didn't crash".)
- Can I make it more deterministic? (Pass the time in, seed randomness, use a temporary folder, use `wiremock`.)

### Non-deterministic bugs

The goal is not a clean repro but a **higher reproduction rate**. Loop the trigger 100×, parallelise, add stress, narrow timing windows, inject sleeps. A 50%-flake bug is debuggable; 1% is not, so keep raising the rate until it's debuggable.

### When you genuinely cannot build a loop

Stop and say so explicitly. List what you tried. Ask the user for: (a) access to whatever environment reproduces it, (b) a redacted captured artifact (debug log with Settings > Advanced > debug logging on, crash output, screen recording), or (c) a run of a build with temporary logging. Do **not** proceed to hypothesise without a loop.

### Completion criterion: a tight loop that goes red

Phase 1 is done when the loop is **tight** and **red-capable**: you can name **one command** (a script path or a test invocation) that you have **already run at least once** (show the invocation and its output, redacted), and that is:

- [ ] **Red-capable**: it drives the actual bug code path and asserts the **user's exact symptom**, so it can go red on this bug and green once fixed. Not "runs without erroring"; it must be able to _catch this specific bug_.
- [ ] **Deterministic**: same verdict every run (flaky bugs: a pinned, high reproduction rate, per above).
- [ ] **Fast**: seconds, not minutes.
- [ ] **Agent-runnable**: you can run it unattended, unless it is way 10.

Reading code to find where to attach the loop is fine. Settling on a cause before the loop goes red isn't: the first fault you find by reading is often real and still not the one that was reported.

### A report without its trace

Often there is only "it crashes when I join". Look for what fits, and fix it when a test goes red, but keep two things apart: **a fault in that place** and **the fault they have**. They are the same once the conditions match: their version, their values, their steps. If yours needs a rarer condition than theirs, say so, say which likely values you tried that did not fail, and ask for the one thing that would decide it, with the exact steps to get it.

## Phase 2: Reproduce + minimise

Run the loop. Watch it go red as the bug appears.

Confirm:

- [ ] The loop produces the failure mode the **user** described, not a different failure that happens to be nearby. Wrong bug = wrong fix.
- [ ] The failure is reproducible across multiple runs (or, for non-deterministic bugs, reproducible at a high enough rate to debug against).
- [ ] You have captured the exact symptom (error message, wrong output, slow timing) so later phases can verify the fix actually addresses it.

### Minimise

Once it's red, shrink the repro to the **smallest scenario that still goes red**. Cut inputs, callers, config, data, and steps **one at a time**, re-running the loop after each cut, and keep only what's load-bearing for the failure.

Why bother: a minimal repro shrinks the hypothesis space in Phase 3 (fewer moving parts left to suspect) and becomes the clean regression test in Phase 5.

Done when **every remaining element is load-bearing**: removing any one of them makes the loop go green.

Do not proceed until you have reproduced **and** minimised.

## Phase 3: Hypothesise

Generate **3–5 ranked hypotheses** before testing any of them. Single-hypothesis generation anchors on the first plausible idea.

Each hypothesis must be **falsifiable**: state the prediction it makes.

> Format: "If <X> is the cause, then <changing Y> will make the bug disappear / <changing Z> will make it worse."

If you cannot state the prediction, the hypothesis is a vibe: discard or sharpen it.

Don't stop to ask which one it is. Test them in order. Ask only when the answer is something only the person can know, such as what they did just before.

## Phase 4: Instrument

Each probe must map to a specific prediction from Phase 3. **Change one variable at a time.**

Tool preference:

1. **A narrower test or assertion** that can only pass under one hypothesis.
2. **Targeted logs** at the boundaries that distinguish hypotheses (`RUST_LOG=kuragari=debug`, `debug()` in `.slint`).
3. Never "log everything and grep".

**Tag every debug log** with a unique prefix, e.g. `[DEBUG-a4f2]`. Cleanup at the end becomes a single grep. Untagged logs survive; tagged logs die.

**Perf branch.** For performance regressions, logs are usually wrong. Instead: establish a baseline measurement (`Instant` around the suspect in a release build, `PREVIEW_BENCH=<ms>` in a release `ui-preview` for how a screen draws, `SLINT_DEBUG_PERFORMANCE=refresh_lazy,console`, `perf`, `EXPLAIN QUERY PLAN` for SQLite), then bisect. Debug builds are not a baseline. Measure first, fix second.

## Phase 5: Fix + regression test

Write the regression test **before the fix**, but only if there is a **correct seam** for it.

A correct seam is one where the test exercises the **real bug pattern** as it occurs at the call site. If the only available seam is too shallow (single-caller test when the bug needs multiple callers, unit test that can't replicate the chain that triggered the bug), a regression test there gives false confidence.

**If no correct seam exists, that itself is the finding.** Note it. The codebase architecture is preventing the bug from being locked down. Flag this for the next phase.

If a correct seam exists:

1. Turn the minimised repro into a failing test at that seam.
2. Watch it fail. If you forced the red by mutating code or a fixture, `diff` against a pristine copy to prove the mutation landed before you trust it.
3. Apply the fix.
4. Watch it pass.
5. Re-run the Phase 1 feedback loop against the original (un-minimised) scenario.

### Look for its siblings

A mistake that was made once was often made again: in the other app, in the screen that was copied from this one, at every other place that calls the same function or trusts the same value. Search for the pattern, not for the name. Fix the ones that the same change covers, and report the rest.

## Phase 6: Cleanup

Required before declaring done:

- [ ] Original repro no longer reproduces (re-run the Phase 1 loop)
- [ ] Regression test passes (or absence of seam is documented)
- [ ] All `[DEBUG-...]` instrumentation removed (`grep` the prefix)
- [ ] Throwaway harnesses, captured responses and recordings deleted
- [ ] The commit and pull request say what the cause was, and which earlier change brought it in, if you can tell (`git log -S`, `git blame`). "Unknown" is better than a guess
- [ ] The message to the person says what was wrong as they saw it, what you tried, and what you couldn't
