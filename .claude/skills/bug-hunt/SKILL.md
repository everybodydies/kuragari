---
name: bug-hunt
description: Look for bugs in Kuragari that nobody has reported yet - in one area such as downloads, the player or sign-in, or in everything merged lately - without repeating what earlier hunts already checked, prove each one, and fix the plain ones. Use when asked for a bug hunt, to find bugs, to check an area or the newest changes for faults, or to look again before a release. For a bug that somebody reported use diagnosing-bugs; for whether a version can go out, release-check.
---

# Bug hunt

Find what goes wrong for people before they do. The tests pass already and the usual way through each screen works, so the bugs that are left sit where two things meet: a late answer and a person who has moved on, two accounts, a new feature and an old one, the second app that never got the fix.

One hunt covers one area. Everything at once gets read once and tried never.

## Rules

1. **A bug is a wrong result for a person**, with the steps that lead there. What only looks wrong in the code is a suspicion, and the report calls it that.
2. **Test servers and made-up accounts only.** Never a real server, list or library.
3. **Repair, don't redesign.** What works as written down but could be nicer goes to the owner as a question. If you can't tell, read the design notes and `docs/design/on-purpose.md`, then ask.
4. **Finding nothing is a result.** Don't fill a report with style remarks or things that would need five accidents in a row.

## 1. See what is known

- **The log of earlier hunts.** The owner's notes, outside this repository, hold what each one checked, at which commit, what was fine, and what was left. If you don't know where, ask. Leave out what was fine and hasn't changed since (`git log <commit>.. -- <files>`), and start with what was left out, what was only read, and what changed.
- **What was fixed**: `git log --oneline --grep '^fix' -- <files>`, and the text of those pull requests. A place with many fixes has more. What one of them says wasn't tried is where to begin.
- **What is under way**: open pull requests, and others who are hunting or changing the same files. Agree on who takes what before you both fix it.

Then write down the area, the commit and the parts of both apps that belong to it. For "the newest changes", list what was merged since the last hunt, and pair the changes with each other: each was tried alone, but nobody tried them together.

## 2. Read with a question in mind

Reading from top to bottom finds little. Take one of these questions through the whole area, then the next. Begin with those that fit it best.

| Ask | Why it finds bugs |
|---|---|
| **Whose is it?** Signing out, another account, an expired sign-in, while something still runs or waits | Work that began for one person ends for the next: downloads, unsent updates, a saved search |
| **What if the answer comes late**, twice, in the wrong order, or not at all? | It lands on a page, a season or an account that isn't there any more |
| **What if it's gone?** Deleted on the server, done by somebody else, the drive unplugged | Saved copies go on saying it is there. "Couldn't" is shown for what simply is over |
| **Who tells the others?** A thing that is kept in memory or on disk, and every way it can change | One of the ways forgets to say so. Often it is the new one |
| **Are there two?** Same name, same file, two versions, one entry for several seasons | They share a file, a picture or a row |
| **What does time do?** A page left open past midnight, the clock put right, a computer that slept, an episode seen again | What was worked out once stands still, or counts as done |
| **What if somebody is quick**, holds the key, clicks twice, goes back halfway? | The second press hits what comes next. `interrupt-ui` has the list |
| **What was it before?** Seen once already, halfway through again, something still waiting for it, an older Undo still open | Tests and people who try it begin with a clean title, and what puts things back takes that for granted |
| **What can't be undone?** Deleting, sending to a list, finishing a rewatch | It happens while Undo still shows, after Cancel, or for more than was asked |
| **Does the message say what happened?** | It names a cause that isn't true, or offers "Try again" where that can't help |
| **Does its twin do the same?** The other app, one title against several, the page against the card's menu | One of them got the rule or the fix, the other works it out in its own way |
| **None, one, thousands** | `break-ui` has the values |

Follow a value from where it comes in to where it is used, across the crates and into both apps. Note a suspicion with what would have to happen, and read on: proving comes next, and by then some have explained each other.

## 3. Try it for real

Reading finds what the code gets wrong, trying finds what nobody thought of. Do both, and start the long build before you read. For shared code one crate is enough (`cargo test -p kuragari-ffi` reaches most of it), and only the screens need the big build.

- **Servers**: `scripts/dev-jellyfin.sh` for Jellyfin. For AniList, Simkl, MyAnimeList and Seerr a small made-up server that answers what you need ("Debug switches" in [DEVELOPMENT.md](../../../docs/DEVELOPMENT.md#debug-switches)), or a real Seerr in Docker without an account of yours.
- **A bad connection**: put [flaky.py](flaky.py) between the app and any of them. It makes answers slow, refuses, hangs up halfway or stays silent, and changes from one to the other while the app runs.
- **The app itself**, with its own empty data: `.claude/skills/release-check/with-data.sh <folder> target/debug/kuragari`. For one screen and the hardest input, `.claude/skills/break-ui/drive.sh`.
- **Several things at once**: a download runs while you watch, a message comes up over the menu, the server goes away in the middle. Then sign out.
- **A few minutes of chance**: random clicks and keys while the connection comes and goes, with an eye on the log. For what can happen in any order, `clash_tests.rs` in `crates/core` shows how a test does it.

The iPhone app needs a Mac. Without one, test what both share in Rust, read the Swift, and say so.

## 4. Prove it

Each suspicion ends as one of three:

- **Proven**: a test goes red, or you saw it in the running app. Write down the steps.
- **Not a bug**: something else prevents it, or it is meant that way. Note it, or the next hunt suspects it again.
- **Open**: it looks real and you couldn't produce it. Say what is missing.

Try to disprove the serious ones as hard as you tried to find them. Ask what somebody would have to do, whether they would, and what they'd lose. That decides the order: lost files and wrong list entries before a wrong word.

## 5. Fix the plain ones

If you were only asked to look, stop after step 4. Hand over the failing tests with the report, so that whoever fixes it doesn't start again.

Follow `diagnosing-bugs`: the test first, then the cause and its siblings, in both apps. If the decision sits where no test reaches it, move it to where one does, most of all when it is about people's data, playback or downloads.

- Bugs that belong together share a pull request. Risky ones get their own.
- Each pull request says which earlier change this cleans up after and who found it: here, a hunt. "Unknown" is better than a guess.
- Look at the fix with the questions from step 2 as well. In earlier hunts most first versions had a fault of their own, and a review found it.
- What needs a choice goes to the owner as one question, with what you would do.

Stop when two questions in a row bring up nothing new, not when the list looks long enough.

## 6. Leave it for the next one

To the owner, short: how many bugs, what each meant for people, what is fixed, what needs an answer, and what you couldn't try.

Then add to the log, outside the repository, as it may name weak spots:

```
## <Area>, <date>, at <commit>
Fixed: <what, pull request>
Found, not fixed: <what, and where its test is>
Fine: <what was tried or read, and how>
Not a bug: <what looked like one, and why it isn't>
Open: <suspicions, and what is missing to settle them>
Not tried: <apps, systems, services>
```

"Fine" is what saves the next hunt its time, so be exact: "a 3 second drop in the middle of a video, on Linux" and not "the player".
