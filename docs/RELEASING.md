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
   missing. Update the licenses with `scripts/licenses.sh`. Download
   [FillerLists' file](https://fillerlists.com/data/all.csv) and update the filler episodes
   with `scripts/filler-list.py all.csv`. Look for security fixes in
   what the Linux download bundles (see [The Linux
   download](DEVELOPMENT.md#the-linux-download)).
4. Run `scripts/docs-check.py --old`, and read the documents at the top of its list next to
   their code: those are the likeliest to be out of date.
5. Once that is merged, tag the commit `v0.10.0`, push the tag, and start the
   build on it (see [GitHub checks and builds](DEVELOPMENT.md#github-checks-and-builds)). It drafts the release
   with its text. Nobody but you sees a draft.
6. Add the iPhone app to the draft, as [below](#release-the-iphone-app).
7. On your own computer, run `scripts/sign-release.sh v0.10.0`. It shows what is new since
   the last release, asks for the key's password for each file, and signs and publishes the
   release. Look through the changes first: the signature says that they are all yours. It
   takes the Linux download only if GitHub proves that it was built from the tag, which
   GitHub does only for a public repository, and the iPhone app only if it is the one built
   on that Mac.
8. With an iPhone app, bring `ios/source.json` up to date, also below.
9. MyAnimeList's agreement (4b) asks for a notice when the app is released, and again with
   each major upgrade. The owner sends it through their support form.

A beta has a tag such as `v0.10.0-beta.1`, with the same number in `Cargo.toml`,
and only `0.10.0` in the xcconfig, as iOS takes no more. Its heading in
`CHANGELOG.md` stays `## Not released yet`, which is then its text.

## The key that signs releases

Kuragari and `scripts/install-linux.sh` only install a version with a signature by this
key, so that somebody who takes over the GitHub account can't send out a changed one. That
only holds while GitHub, its secrets and every agent never get the key or its password.
A first install isn't protected, because the install script is on GitHub too.

Make it once, on your own computer, with [minisign](https://jedisct1.github.io/minisign/):

1. `mkdir -p ~/.minisign && minisign -G -p ~/.minisign/kuragari.pub -s ~/.minisign/kuragari.key`.
   minisign 2 also needs `-E` after `-G`: the install script can't check its newer kind of
   key. Choose a long password that you use nowhere else.
2. Keep two copies of `kuragari.key` away from this computer, such as one in a password
   manager and one on a USB stick, and the password in the password manager.
3. Put the last line of `kuragari.pub` into `KEYS` in `src/updates/signature.rs` and
   `keys` in `scripts/install-linux.sh`. It begins with `RW` and isn't secret.

- **The key leaked:** make a new one. In the next release, `KEYS` has only the new one and
  `keys` has both, but sign that release with the old key, or no installed Kuragari takes
  it. Sign with the new one from then on, and take the old one out of `keys`. Who skipped
  that release has to install by hand, so say so in the notes.
- **The key is lost:** make a new one and put it into both places. The signing script
  refuses it, because no installed Kuragari takes such a release: sign and publish that one
  by hand, and tell everybody to install it with the install script.

## Release the iPhone app

Feather and other signing apps read `ios/source.json` from `main` and download
the app file from the GitHub release, both without signing in. So this only
works while the repository is public. The app contains a GPL build of mpv:
whoever gets the file must be able to get Kuragari's source code too.

1. Have the `v*` release drafted as above. The iPhone app goes into the same one:
   the desktop app looks for updates in the newest release, so one with only
   the iPhone app would hide the Linux version from it.
2. On a Mac, check out the tag and run `scripts/ios-ipa.sh`. It takes the
   version from `Cargo.toml` and stops if the app contains paths of your Mac.
3. While it is still a draft, `gh release upload v0.9.0 target/ios-ipa/*`. That is the app file, and the
   source code of mpv, FFmpeg and their libraries in it, which the GPL asks
   for. After an update of kuragari-player, `scripts/ios-mpv-sources.py` may ask you to
   look up new versions of the libraries first.
4. Sign and publish the release on the same Mac.
5. Only then, on `main`, run
   `scripts/ios-source.py target/ios-ipa/Kuragari-0.9.0.ipa` and commit
   `ios/source.json`. Feather shows the text from `CHANGELOG.md`. Before
   the release is published, Feather would offer a file that isn't there.

Signing apps don't know our signature. It is there for people who want to check the file
themselves: `minisign -Vm Kuragari-0.9.0.ipa -P` and the key in `src/updates/signature.rs`.
`ios/source.json` also has the file's SHA-256, which AltStore compares. Feather's documents
don't say whether it does. Neither stops somebody who has the GitHub account.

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
