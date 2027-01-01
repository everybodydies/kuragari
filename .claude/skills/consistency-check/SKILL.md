---
name: consistency-check
description: Find where Kuragari looks, reads or behaves differently from itself - between its screens, menus, windows and messages, or between the desktop and the iPhone app - and hand it over as a page with now and after pictures, a tick and a note on each point, and a button that copies the picks. Use when asked whether an app or a part of it is consistent, whether things are named, placed or behave the same everywhere, to repeat the consistency check, or to make any list of suggestions to pick from "like last time", and also when somebody pastes back the picks copied from such a page. Has a short form for one change - use it before opening or merging any pull request that changes what people see, read, tap or press. For one screen's design use impeccable, for hard data break-ui, for motion interrupt-ui.
---

# Consistency check

The person gets one page: every difference as a numbered point, the most bothersome first, each with how it is now, a suggestion, and pictures of both. They untick what they don't want, write notes and paste the copied text back. Only then does anything in the app change.

**For one change or pull request, none of that is needed: go to [Only one change](#only-one-change).**

This skill has three tools beside it:

- [page/](page/index.html): the page. Copy the folder, then change only its `<title>` and [points.js](page/points.js), which explains itself.
- [draw.js](draw.js): cuts the same part out of the now and after pictures, or draws the change on top of the real picture. Its top says how.
- [check.js](check.js): tries the finished page at both sizes and can pack it into one file for a phone.

## Rules

1. **Change nothing in the app before the picks.** Trial changes for pictures stay on a branch that is thrown away.
2. **A picture for every point that can be seen.** Now and after, side by side. Points without one get asked about. Pure wording gets now and after as text.
3. **Check every point twice**, in the code and in the running app or a picture of it. Drop what turns out wrong: "nothing shows that a filter is on" fell away once the picture showed the violet button.
4. **Say what is not real.** A drawing is called a drawing, made-up titles are called that, and a point that was only read in the code says so. Made-up data can also be wrong itself: before a text on a picture becomes a point, find the code that writes it in the real app.
5. **Numbers stay.** Once a page has been shown, don't sort or number it again; new points go at its end. A new check is a new page with numbers and an `id` of its own.

## 1. Agree on the parts

Go by what was asked. If a number was asked for, keep to it and say in a line under `left` what was left out. For a whole app, split it so that one list has about 10 to 20 points: the desktop is one part, the iPhone is two (full screens; menus, windows and messages). Each part gets its own page. Whoever checks a part tells the others what falls between them, so that nothing is on two lists.

## 2. Know the rules, then compare

Read `docs/DESIGN.md` and the files in `docs/design/` for the part. `docs/ACTIONS.md` and `docs/BOTH-APPS.md` are long: list their headings and read only the ones about the part. [on-purpose.md](../../../docs/design/on-purpose.md) lists the differences that look like mistakes and aren't. A difference that one of them explains is meant to be there: leave it out, unless it bothers so much that the rule itself should change. Then say that in the point.

If there was a check before, look at its list and what was picked. Leave out what is being built or was turned down. A point that is still open can come again: say that it was on the last list. If you can't find out what was picked, leave the old points out and ask in the message.

Go by the thing, not by the screen: take one row, find every place that has it, and compare them.

| Compare | For example |
|---|---|
| Names | One thing with two names, one word with two meanings, "Try again" and "Try Again" |
| Texts | Empty pages, errors, notices, help texts, plurals, the order in "Series · 2024" |
| Menus | Right-click, hold, "…", filter, swipe: same entries, same order, deletes last |
| Buttons | Which side yes and no are on, main and side buttons, colors, red for deleting |
| Icons | One icon for two things, two icons for one thing |
| What a tap, click or key does | The same poster opens a page here and plays there; a key that works on some pages only |
| Asking and undoing | A question here, Undo there, both somewhere else |
| Messages | Tick, info sign or error; a window in the middle or a message at the edge |
| Layout | Edges, widths, sizes of covers and headings, what stays when you scroll |
| States | Loading, empty, offline, not connected, failed: what is shown and which way on is offered |
| Settings | Where a setting is, what it is called, how links look |
| The other app | Everything above, desktop against iPhone, unless the platform is the reason |

Write each find down at once with its places (`file:line`), what differs, a suggestion and the picture it needs. Suggest what most places do already, or what the person chose before for something similar.

## 3. Take the pictures of now

- **Desktop**: `ui-preview`, as in "Render it" of [break-ui](../break-ui/SKILL.md).
- **iPhone**: needs a Mac. Start the app with `-demo` in the simulator (the switches are in [IPHONE.md](../break-ui/IPHONE.md)), or use "See one iPhone screen as a picture" in `docs/DEVELOPMENT.md`. If somebody else has the Mac, send them one list, not many questions: file name, how to start the app, what must be on the picture, the most needed first. Ask for whole screens in full size from one build and one iPhone, and for what couldn't be shown. Don't hold up their other work for it.

If the pictures were given to you and one is missing, don't leave the point without: draw a menu or a window from the code with `draw.js`, now and after, and call both drawings.

Open every picture and check the finds on it. Pictures also show what the code doesn't: add that.

## 4. Make the pictures of after

- **Desktop**: change it on a throwaway branch, with the live preview (`docs/DEVELOPMENT.md`), and take the same picture again.
- **iPhone**: a real picture if the Mac is free, otherwise a drawing with `draw.js`.

Cut to the part that differs, the same cut for both, with enough around it to know the place. It has to be readable on a phone, where tall pictures get half the width each and wide ones stand below each other. Look at every pair before it goes on the page.

## 5. Fill the page

Copy `page/` into a new, empty folder outside the repository, put the pictures in its `img/`, and replace the examples in `points.js`.

- Sort by how much a point bothers while using the app: first what misleads or costs something (a delete that sounds bigger than it is, one word with two meanings), then what looks wrong, then words. Join small wordings into one point.
- Write for somebody who doesn't know the code: name the page and the words on the screen, no file or component names. Title: the difference in a few words. Now: what happens where. Suggestion: one, in a sentence. If there is a real choice, suggest one and name the other.
- Say in the suggestion when it changes the other app too.
- Under `fine`, name what was compared and is fine. Under `left`, the smaller differences that aren't on the list and what couldn't be judged, such as how smooth an animation is. A sentence or two each.

Before handing it over, run `node check.js <page folder>`. It opens the page at 393 and 1200 wide, says what the red box at its top lists, and tries ticks, notes, reload and copying. Look at the pictures it takes.

Publish it as a private page if you have a tool for that, all files together and the pictures in `img/`. Otherwise add `--one-file <name>.html`, which packs everything into one file: a phone can't open a folder. Its file preview may not run the page, so say that it has to open in a browser and that writing the numbers is enough too.

Hand it over in a few sentences: how many points, the two or three that matter most, what has no picture and why, that nothing has changed yet.

To change the page later, publish it at the same address and leave the ids and the check's `id` alone, or ticks and notes are lost. Keep the folder, with `drawings.js`, where a later session finds it, and say where: the picks only make sense beside what the page showed, and the next check needs to know what was turned down.

## 6. After the picks

The copied text looks like this:

```
iPhone menus picks: 1, 2, 4
2: a note on a picked point
Not picked, 3: a note on a point that was unticked
Anything else: a note on none of them
```

1. Answer the questions first, in the notes and under "Anything else". A question such as "what do you mean?" on a picked point means that the tick isn't a yes yet: explain what one taps and then sees, and wait for the answer with this point only. If the question is what was checked, go by `fine` and `left`. If they don't say it, say that you can't tell, and offer to look.
2. A note goes before the suggestion. If the same thing exists in another view of that page, change it there too. If the other app does the same and the page didn't say that it changes too, make that a new point. If a pick or note goes against an earlier decision, ask which one counts.
3. What isn't picked stays as it is. Write that this was decided, with the reason if they gave one, into `docs/design/on-purpose.md`, whose top says what goes there and what elsewhere. Otherwise the next check brings it again. It can go in with the other changes.
4. Order: what misleads first, then small before large, and what waits for an answer last. Points in the same files go into one pull request or after each other. Settle who builds what where two parts or both apps share a point, before anybody starts.
5. Build it like any other change (`AGENTS.md`). Write the new rule into `docs/DESIGN.md`, `docs/ACTIONS.md` or the screen's file, or the difference comes back.
6. The pick is the yes for what the page showed. Show a real picture before merging when the result differs from it, when a note changed it, or when the point had no picture.
7. What you find on the way goes back to the person as a new point with the next number, and isn't built before they pick it. A few fit in a message, more go on the page.

If they only want a plan first, give it in this order: the answers, what happens to each point, the order, the new points, and what you need from them.

## Only one change

Before a pull request is merged, find out whether it leaves the app different from itself. This is cheap now: whoever made the change still knows it, and nobody has got used to the result. It takes no page and no picks.

1. **List what people will notice.** Go through `git diff origin/main...HEAD` and write down each text, name, icon, colour, menu entry, key, button, tap, message, state and place that is new, changed or gone. Shared code counts too: one line in `crates/core` can change words in both apps. If the list is empty, say so and stop.
2. **Find its relatives.** For each entry, look for every other place in both apps that shows or does the same thing, by the thing and not by the changed file. For a changed word, search for the old one in all its forms: other capitals, the plural, put together from parts, in the shared code, the made-up data, the documents and the tests. Made-up data that already has the new word hides that the real app doesn't. After a replacement in many places, also read the changed sentences: a verb or a name may have been caught with it. For a new action, take each table in `docs/ACTIONS.md` that has the same kind of thing. For a layout or state, look at the pages that are built alike.
3. **Compare in both directions.** Does the new thing follow what the others do? And do the others still fit now, or did the change leave some of them behind? The second is missed most, because those files aren't in the diff.
4. **Take out what is settled**: what `on-purpose.md`, `docs/DESIGN.md` or the tables explain, and what a test already checks: `cargo test -p kuragari-alike` finds old words, a name with two icons, a menu in another order, an entry that only one app has or that is missing in `docs/ACTIONS.md`, swapped buttons, other key hints and settings named differently in the two apps. A difference that is meant to be there goes into the list beside the test.
5. **Look at the changed screen** beside one relative, in `ui-preview` or the simulator. If that can't be done here, say so.

Then sort what is left, each with its places (`file:line`):

| What | Do |
|---|---|
| The change breaks a rule that is written down, or forgot some relatives | Belongs to this change. Fix it there if the change is yours, otherwise report it |
| The change is better than its relatives, or there is no rule | A choice for the owner: one question with your suggestion. Don't hold back the rest for it |
| The change is different for a good reason | Add its line to `on-purpose.md` in the same pull request |
| It was like that before and the change doesn't touch it | Mention it in a line. Don't widen the change |

Say the result in the pull request in a few lines: what was compared, what was fixed, what is open. "Nothing found" also needs the places you compared, or nobody can tell it from not having looked.
