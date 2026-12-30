---
name: release-check
description: Go through everything that has to be right before a new version of Kuragari goes out - tests of both apps, updating from the last version without losing sign-ins or downloads, change notes, privacy policy, known security holes, licenses, documents and open pull requests - and say what still stands in the way. Use when asked whether Kuragari is ready for a release or a beta, what is left to do before one, to prepare or plan a version, or to repeat the release check. It never releases anything or starts a build on GitHub. For making the release itself follow docs/RELEASING.md, for a pull request's code use /code-review.
---

# Release check

The owner gets one answer: this version can go out, or it can't yet and this is missing. Everything here serves that answer.

Two tools are beside this file:

- [quick.py](quick.py): what a script can check, in under a minute. It only reads.
- [with-data.sh](with-data.sh): runs a version of the Linux app with data and a keyring of its own, to try an update without touching real data. Its top says how.

## Rules

1. **Check, don't release.** Raising the version, tagging, publishing, merging and starting a build on GitHub are steps of [RELEASING.md](../../../docs/RELEASING.md), and the owner decides each. "Is it ready?" is no yes to any of them. Building and testing on your own computer is fine.
2. **Not checked is not fine.** Each point is fine, wrong, for the owner, or not checked. Say how you checked it: run, tried, or only read. "The tests passed last week" is about another commit. If a Mac or a real iPhone is missing, that part is not checked, however likely it is to work.
3. **A result belongs to one commit.** Write down which. When something is merged after it, repeat the parts it touches, and the tests always.
4. **Keep weak spots private.** A known hole that isn't fixed, and why something is held back, go to the owner only: not into a pull request, commit, issue or change note. The report stays outside the repository.
5. **Decided is decided.** Find the last report and what the owner has said about this release, such as what comes later or which risk is accepted. Name those in a line, with what has changed since, and don't ask again.

## 1. What goes out

Before you check anything, settle: which commit, which app or both, which number, and since which version. The number follows "Versions and change notes" in [DEVELOPMENT.md](../../../docs/DEVELOPMENT.md#versions-and-change-notes). Take what isn't said from the documents and the last report, and state it as your assumption.

An app that isn't part of this release still has to build and pass its tests, but its other gaps don't stop it. List them apart.

In a first release there is no version to compare with. Compare with the builds that people already use, if there are any, and read the texts as somebody who has never seen Kuragari.

## 2. Start the long ones, then the script

Start `cargo test --workspace` first, and ask for the Mac if somebody else has it. The tests and a release build each compile the screens, which takes about 10 GB of memory, so the build comes after them. Checking the package in its container adds about a quarter of an hour. Meanwhile run `quick.py`, with `--next` if the number is known. It prints four kinds of lines: what is `Wrong`, what you have to `Look at`, what is `Fine` and what it could `Not run`. The `Look at` lines are your work list for step 3, not a result.

Others go on merging while you check. Stay on the commit you chose. At the end list what came in since and what it touches, and say that the tests have to run once more on the commit that goes out.

## 3. The parts

| Part | What to do | It is fine when |
|---|---|---|
| Tests | `cargo test --workspace`, and `scripts/ios-test.sh` on a Mac. With Docker also the live tests against a real Jellyfin ("Testing" in DEVELOPMENT.md), before the update test: they use the same account and reset what was watched. | All pass on this commit. A test that skipped itself didn't pass, and some skip without a word: look for the variables they wait for (`grep -rn JELLYFIN_TEST_ crates`). |
| The app itself | Start the build people will get, or the nearest one you can make, and use it: sign in, open a title, play, skip, download, quit, start again. Then what is new in this version. | You saw it work. Name what you couldn't try. |
| What changed | For each commit since the last version: does the code do what its title says, and can people reach it in the app? A title is a claim. Something can be merged half, unused, or taken out only in the documents. Has anybody tried the new things together? If not, offer the owner a `bug-hunt` over the newest changes. | Each change is really there, or really gone, in each app that it names. |
| Updating | See below. | Everything from the old version is there in the new one. |
| Change notes | Read the commits that `quick.py` lists next to `CHANGELOG.md`. Each thing people notice has its line, and each line is true, new since the last version, and in the app that it names. What people lose or have to do is said, too. | Somebody who only reads the notes isn't surprised by the app. |
| Privacy | For each server and each change that sends something: does [PRIVACY.md](../../../docs/PRIVACY.md) say who gets what? Look at the code that sends, not only at the address: a new field to an old server counts. Then the other way round: is everything the policy promises still true, also "delete it"? | Policy and code say the same. |
| Known holes | `cargo audit`. For what both downloads bundle, look up each version on the web, video, network and encryption parts first: is there a newer fixed one, and can Kuragari reach the broken code at all? Go through all fixes between our version and the newest, not the first few, also those that wait on its release branch without a version yet, and in the project's own notes as well as in lists of holes. | No known hole that a file or a server could use. One that is left is a point of its own in the message, with the worst it allows. |
| Risky changes | Since the last version: sign-in, passwords and tokens, deleting, writing to accounts or servers, the updater. Was each one reviewed and tried? `/security-review` for those that weren't. | Each has a review you can name. |
| Licenses | `scripts/licenses.sh`. If the file changes, that change goes in. | It runs through and changes nothing. |
| Documents | Read the ones that `quick.py` names, and README and user guide: the install steps, the systems, the pictures. | A new person gets it running with them. |
| Open work | For each open pull request and bug report: must it be in, or can it wait? Does a merged one need a second part that is still open? | Nothing half done goes out. |
| Around it | What has to be true outside the code: is the repository public, so that installer, updater and links work? Does a service want to be told? | The owner knows which steps are theirs. |

Go deeper where this version changed the most. A part that hasn't been touched since the last check needs a line, not an hour. Holes are the exception: new ones turn up in old versions.

### Updating from the last version

This is the part that no test covers and that costs people the most when it breaks. Do it with real builds, the last published one and the new one, not by reading the code that converts the data.

1. Start the old version with `with-data.sh` and an empty folder. Sign in to a test server (`scripts/dev-jellyfin.sh`), change a few settings, start a download and pause it, play something halfway. The test videos are small, so a download is over before you can pause it: hold the server with `docker pause` while you start it. Quit it the normal way.
2. Copy the folder. Trying again needs the untouched state. A copy only counts when it runs at the original path: downloads are saved with their full path.
3. Start the new version with the same folder.
4. Read in the log that it is the new version that runs. It has to be signed in without asking, with the same settings, downloads and place in the video, and the log has no new errors. Then quit and start it once more: some changes only show on the second start.
5. If there is an older data folder with more in it, kept from an earlier check, start that as well, as a copy at the path it had. Keep the one from step 2 for the next check.
6. What you left out of step 1 wasn't tested. Services you can't sign in to here, such as the trackers: look up in [data.md](../../../docs/architecture/data.md) under which key their sign-in is saved, and compare that part of the code with the old version.

On the iPhone the same goes in a simulator, by installing the new build over the old one.

Also ask what someone gets who skipped a few versions, and what happens to a setting whose meaning changed.

### Looking back

What needed polish more than once since the last version? Go through its fixes. The pull request of each says what it cleans up after and who found it. Where that line is missing, work it out from the history or count it as unknown.

1. Put the fixes that have the same cause together: a change that came in without one of its parts, one app that got it and the other didn't, a screen nobody opened at the smallest size.
2. For the largest group, ask what one thing would have prevented it. Prefer something that works by itself, such as a test or a shared part, to a rule that somebody has to remember. If it exists already and still let these through, say why.
3. Count how many of the fixes the owner found themselves, and compare the share with the last report. The number to bring down is that one, not the number of fixes: a hunt that finds a lot is a good sign. If the last count covers another length of time, say so.

This never stops a release, and it ends in one suggestion, not in a list.

## 4. Sort what you found

It stops the release if somebody would lose data or a sign-in, the app wouldn't start or play, a stranger could use a hole, the privacy policy or a license would be untrue, or people would be stuck on this version because updating is broken. Those can't be repaired by the next version, or only for people who still get it.

Everything else goes on the list for after it, however ugly: a release that waits for every flaw never goes out. If you aren't sure, say what would happen to whom, and let the owner decide.

Prove a finding before it counts: in the running app, with a test, or by reading the code that really runs. Look up whether it was there in the last version too. If it was, it only stops the release if it would have stopped that one.

Small gaps in the paperwork (change notes, licenses, documents) you can prepare right away, in one pull request. Bugs get a pull request each, as `AGENTS.md` says.

## 5. Hand it over

Lead with the answer, then only what the owner has to do or decide. It has to be readable on a phone:

```
**<Version> can go out | can't go out yet: <the one or two reasons>.** Checked at <commit>.

**Has to happen first**
- <what, what it means for people, and who does it>

**You decide**
- <the question, and what you would do>

**Not checked**
- <what, and what it would take>

**Fine:** <the other parts, in one sentence>

**Looking back:** <what needed polish more than once, and the one thing that would have prevented it>. You found <n> of <all> fixes yourself, last time <n> of <all>.
```

Leave out a heading that has nothing under it, but never "Not checked". Write what a person would notice, not the names of files or tools. If only the owner's own steps are missing, the version can go out.

Put the long version, a table with each part, its result and how it was checked, in a file outside the repository where the next check finds it, with the commit, the versions of what is bundled, the risks that were accepted, the count of fixes by who found them, and what was left for later. The next check starts from there.

When the owner says to go on, continue with [RELEASING.md](../../../docs/RELEASING.md).
