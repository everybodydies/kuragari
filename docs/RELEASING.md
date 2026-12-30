# Releasing Kuragari

Only when the owner asks for a release. What a line in the change notes looks like, and
which number comes next, is in [DEVELOPMENT.md](DEVELOPMENT.md#versions-and-change-notes).

## Make a release

First go through the `release-check` skill (`.claude/skills/release-check/SKILL.md`): it
says whether something still stands in the way. It covers more than the steps here.

1. Pick the number. Write it into `Cargo.toml` (`[workspace.package]`)
   and `ios/Config/Kuragari.xcconfig` (`MARKETING_VERSION`), and run
   `cargo check` once, which updates `Cargo.lock`.
2. In `CHANGELOG.md`, turn `## Not released yet` into the number and the day,
   such as `## 0.10.0 (2027-01-19)`. The next change adds a new
   `## Not released yet` above it.
3. Run `scripts/changelog.py v0.10.0`. It prints the text for the release, or says what is
   missing. Update the licenses with `scripts/licenses.sh`, and look for security fixes in
   what the Linux download bundles (see [The Linux
   download](DEVELOPMENT.md#the-linux-download)).
4. Run `scripts/docs-check.py --old`, and read the documents at the top of its list next to
   their code: those are the likeliest to be out of date.
5. Once that is merged, tag the commit `v0.10.0`, push the tag, and start the
   build on it (see [GitHub builds](DEVELOPMENT.md#github-builds)). The text goes onto the
   Releases page by itself.
6. Add the iPhone app, as [below](#release-the-iphone-app). Not for 0.9.0: the iPhone app
   follows later.
7. MyAnimeList's agreement (4b) asks for a notice when the app is released, and again with
   each major upgrade. The owner sends it through their support form.

A beta has a tag such as `v0.10.0-beta.1`, with the same number in `Cargo.toml`,
and only `0.10.0` in the xcconfig, as iOS takes no more. Its heading in
`CHANGELOG.md` stays `## Not released yet`, which is then its text.

## Release the iPhone app

Feather and other signing apps read `ios/source.json` from `main` and download
the app file from the GitHub release, both without signing in. So this only
works while the repository is public. The app contains a GPL build of mpv:
whoever gets the file must be able to get Kuragari's source code too.

1. Publish the `v*` release as above. The iPhone app goes into the same one:
   the desktop app looks for updates in the newest release, so one with only
   the iPhone app would hide the Linux version from it.
2. On a Mac, check out the tag and run `scripts/ios-ipa.sh`. It takes the
   version from `Cargo.toml` and stops if the app contains paths of your Mac.
3. `gh release upload v0.9.0 target/ios-ipa/*`. That is the app file, and the
   source code of mpv, FFmpeg and their libraries in it, which the GPL asks
   for. After an update of MPVUI, `scripts/ios-mpv-sources.py` may ask you to
   look up new versions of the libraries first.
4. On `main`, run
   `scripts/ios-source.py target/ios-ipa/Kuragari-0.9.0.ipa` and commit
   `ios/source.json`. Feather shows the text from `CHANGELOG.md`. Only do this
   after the upload, or Feather offers a file that isn't there.

## When something goes wrong

- **The build fails.** Nothing is published before the tests and the Linux build are
  through. Fix it, delete the tag, tag the new commit and start the build again. If it
  was only the runner, start it again on the same tag.
- **A published version is broken.** Hide it first:
  `gh release edit v0.10.0 --prerelease --latest=false`. The version before it is the
  newest again, and Kuragari no longer offers the broken one. Then release the fix with a
  higher number: an update is only offered to a lower one, so whoever has the broken
  version would never get a repaired one with the same number. For the iPhone app, take
  the version out of `ios/source.json` on `main` as well.
- **The text is wrong.** Correct `CHANGELOG.md` on `main`, then the release on its page.
