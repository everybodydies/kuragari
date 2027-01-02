#!/usr/bin/env python3
"""Shows which desktop screens a change alters: pictures of ui-preview, before and after.

    scripts/screens.py BEFORE AFTER REPORT [SCREEN...]

BEFORE and AFTER are two built ui-preview files, REPORT is the page to write. Without a
SCREEN it takes all in the list below. Everything in the pictures is made up. Needs faketime
and what .claude/skills/break-ui/drive.sh does, and takes about four minutes on four cores.

Each version is photographed twice. What differs between two pictures of the same version
moves by itself, such as a countdown or the cursor in a field, and isn't compared.

.github/workflows/screens.yml runs it. A change is no error: it may be meant.
"""

import base64
import html
import os
import shlex
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SIZE = "1280x800"
# As ui-preview calls them. One for each page, and the states people see most.
SCREENS = """
signin home home-empty home-offline library library-filtered details details-series details-episode-page
search search-none search-lists settings settings-connected lists lists-simkl lists-discover find browse
anime title-film title-seerr person calendar calendar-month downloads downloads-show downloads-requests
player-paused player-skip player-upnext player-error
""".split()
# A playing video hides its controls after a moment. The mouse brings them back.
AWAKE = ("move:640,200", "wait:500")
# Two drawings of the same thing can be this far apart, in percent of a colour.
SAME_COLOUR = "3%"
# "Ends at 23:07" would be another time in each picture.
CLOCK = "@2026-12-23 20:00:00"
DRIVE = Path(__file__).resolve().parent.parent / ".claude/skills/break-ui/drive.sh"


def shoot(program, screen, folder):
    """Whether there is a picture of it. A busy computer may need a second try."""
    env = {**os.environ, "BIN": str(program), "OUT": str(folder), "LIMIT": "60"}
    why = ""
    steps = ["wait:1500", *(AWAKE if screen.startswith("player-") else ()), f"shot:{screen}"]
    for _ in range(3):
        done = subprocess.run([DRIVE, screen, SIZE, *steps], env=env, capture_output=True, text=True)
        if "unknown screen" in done.stdout + done.stderr:
            # It shows Home instead.
            why = ["this version doesn't know it"]
            break
        if done.returncode == 0 and (folder / f"{screen}.png").exists():
            return True
        why = done.stderr.strip().splitlines()[-1:] or [f"exit {done.returncode}"]
    print(f"No picture of {screen} in {folder.name}: {why[0]}", file=sys.stderr)
    return False


def at_eight(program, script):
    """A way to start the program at the same time of the same day. Only the day's clock: what
    moves has one of its own."""
    command = shlex.join(["faketime", "-f", CLOCK, str(Path(program).resolve())])
    script.write_text(f'#!/bin/sh\nTZ=UTC FAKETIME_DONT_FAKE_MONOTONIC=1 exec {command} "$@"\n')
    script.chmod(0o755)
    return script


def differs(one, other, out):
    """Writes where two pictures differ as white on black."""
    subprocess.run(
        ["convert", one, other, "-compose", "difference", "-composite", "-separate", "-evaluate-sequence", "max",
         "-threshold", SAME_COLOUR, out],
        check=True,
    )


def changed(screen, rounds, work):
    """How many pixels a change altered, the picture with them, and which part of the screen
    moves by itself."""
    b1, b2, a1, a2 = (r / f"{screen}.png" for r in rounds)
    moves, real = work / f"{screen}-moves.png", work / f"{screen}-real.png"
    differs(b1, b2, work / f"{screen}-b.png")
    differs(a1, a2, work / f"{screen}-a.png")
    # Somewhat wider, because a countdown stops at other numbers each time.
    subprocess.run(
        ["convert", work / f"{screen}-b.png", work / f"{screen}-a.png", "-compose", "lighten", "-composite",
         "-morphology", "Dilate", "Square:12", moves],
        check=True,
    )
    differs(b1, a1, work / f"{screen}-all.png")
    subprocess.run(["convert", work / f"{screen}-all.png", moves, "-compose", "minus_src", "-composite", real], check=True)
    return round(white(real) * 1280 * 800), real, white(moves)


def white(path):
    """The white part of a black picture, from 0 to 1."""
    done = subprocess.run(["convert", path, "-format", "%[fx:mean]", "info:"], check=True, capture_output=True, text=True)
    return float(done.stdout)


def picture(path, title):
    data = base64.b64encode(path.read_bytes()).decode()
    return f'<figure><figcaption>{title}</figcaption><img alt="{title}" src="data:image/png;base64,{data}"></figure>'


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    before, after, report, *only = sys.argv[1:]
    screens = only or SCREENS
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(os.cpu_count()) as pool:
        work = Path(tmp)
        rounds = [work / name for name in ("before", "before-again", "after", "after-again")]
        before, after = at_eight(before, work / "start-before"), at_eight(after, work / "start-after")
        there = {}
        for folder, program in zip(rounds, (before, before, after, after)):
            folder.mkdir()
            there[folder] = dict(zip(screens, pool.map(lambda s: shoot(program, s, folder), screens)))

        names, parts, missing, new, broken, restless = [], [], [], [], [], []
        for screen in screens:
            old, now = (all(there[r][screen] for r in pair) for pair in (rounds[:2], rounds[2:]))
            if not now and not old:
                broken.append(screen)
            elif not now:
                missing.append(screen)
            elif not old:
                new.append(screen)
            else:
                pixels, where, moving = changed(screen, rounds, work)
                if moving > 0.1:
                    restless.append(f"{screen} ({moving:.0%})")
                if pixels:
                    names.append(screen)
                    parts.append(
                        f"<h2>{html.escape(screen)}</h2><p>{pixels:,} pixels</p><div>"
                        + picture(rounds[0] / f"{screen}.png", "Before")
                        + picture(rounds[2] / f"{screen}.png", "After")
                        + picture(where, "Where")
                        + "</div>"
                    )
            if old != now:
                folder = rounds[2] if now else rounds[0]
                title = "New, or couldn't be shown before" if now else "Can't be shown any more"
                if (folder / f"{screen}.png").exists():
                    parts.append(f"<h2>{html.escape(screen)}</h2><div>{picture(folder / f'{screen}.png', title)}</div>")

    say = [f"{len(names)} of {len(screens)} screens look different" + (f": {', '.join(names)}" if names else ".")]
    if new:
        say.append(f"Only after the change: {', '.join(new)}")
    if missing:
        say.append(f"Can't be shown after the change: {', '.join(missing)}")
    if broken:
        say.append(f"Can't be shown in either version: {', '.join(broken)}")
    if restless:
        say.append(f"Moves by itself, so this much wasn't compared: {', '.join(restless)}")
    Path(report).write_text(
        '<!doctype html><meta charset="utf-8"><title>Kuragari: screens before and after</title><style>'
        "body{background:#111;color:#eee;font:16px system-ui;margin:24px}div{display:flex;flex-wrap:wrap;gap:16px}"
        "figure{margin:0;flex:1 1 560px;max-width:1280px}img{width:100%;border:1px solid #444}</style>"
        "<h1>Screens before and after</h1>" + "".join(f"<p>{html.escape(line)}</p>" for line in say) + "".join(parts),
        encoding="utf-8",
    )
    print("\n\n".join(say))
    # A screen that stops or stays empty is never meant.
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
