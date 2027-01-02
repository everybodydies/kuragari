#!/usr/bin/env python3
"""Writes crates/core/src/filler/fillerlists.json, the filler episodes that the apps mark.

    scripts/filler-list.py all.csv

all.csv is FillerLists' file with every show: https://fillerlists.com/data/all.csv. Download
it again before a release.

FillerLists counts a show's episodes through. AniList, which Kuragari matches by, splits
some shows into several entries, so ENTRIES says which part is which entry. The script
stops when a show with filler isn't in there or has more episodes than its entries.
"""

import csv
import json
import re
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "crates/core/src/filler/fillerlists.json"
# A show's entries on AniList in order, each with its number of episodes. None: the rest.
ENTRIES = {
    "one-piece": [(21, None)],
    "bleach": [(269, 366)],
    "naruto-shippuden": [(1735, 500)],
    "naruto": [(20, 220)],
    "black-clover": [(97940, 170), (195604, 13)],
    "boruto": [(97938, 293)],
    "my-hero-academia": [(21459, 13), (21856, 25), (100166, 25), (104276, 25), (117193, 25), (139630, 25), (163139, 21), (182896, 11)],
    "dragon-ball-z": [(813, 291)],
    "fairy-tail": [(6702, 175), (20626, 102), (99749, 51)],
    "dragon-ball": [(223, 153)],
    "inuyasha": [(249, 167), (6811, 26)],
    "hunter-x-hunter": [(11061, 148)],
    "demon-slayer": [(101922, 26), (129874, 7), (142329, 11), (145139, 11), (166240, 8)],
    "blue-exorcist": [(9919, 25), (21861, 12), (158931, 12), (176311, 12), (185880, 12)],
    "fullmetal-alchemist-brotherhood": [(5114, 64)],
}
# Their ids on TheTVDB and TMDB, so the apps ask nothing about other shows.
IDS = {
    "one-piece": (81797, 37854),
    "bleach": (74796, 30984),
    "naruto-shippuden": (79824, 31910),
    "naruto": (78857, 46260),
    "black-clover": (331753, 73223),
    "boruto": (321285, 70881),
    "my-hero-academia": (305074, 65930),
    "dragon-ball-z": (81472, 12971),
    "fairy-tail": (114801, 46261),
    "dragon-ball": (76666, 12609),
    "inuyasha": (71361, 35610),
    "hunter-x-hunter": (252322, 46298),
    "demon-slayer": (348545, 85937),
    "blue-exorcist": (248035, 38464),
    "fullmetal-alchemist-brotherhood": (85249, 31911),
}


def read(path):
    """Every show in the file with its episodes' numbers and types, by its name in FillerLists' links."""
    shows = {}
    with open(path, encoding="utf-8-sig", newline="") as file:
        for row in csv.DictReader(file):
            slug = re.sub(r"[^a-z0-9]+", "-", row["show"].lower()).strip("-")
            shows.setdefault(slug, {})[int(row["n"])] = row["type"]
    return shows


def split(slug, count, filler):
    """The numbers in `filler` by AniList entry, counted from its first episode."""
    if slug not in ENTRIES or slug not in IDS:
        raise SystemExit(f"{slug} has filler: add it to ENTRIES and IDS in {__file__}.")
    known = [length for _, length in ENTRIES[slug]]
    if None not in known and count > sum(known):
        raise SystemExit(f"{slug} has {count} episodes, its entries in ENTRIES {sum(known)}: add the new one.")
    entries, before = {}, 0
    for anilist, length in ENTRIES[slug]:
        last = before + length if length else count
        numbers = [n - before for n in filler if before < n <= last]
        if numbers:
            entries[str(anilist)] = {"filler": numbers}
        before = last
    return entries


def main(path):
    shows = read(path)
    missing = ENTRIES.keys() - shows.keys()
    if missing:
        raise SystemExit(f"{path} doesn't have {', '.join(sorted(missing))}, only {', '.join(sorted(shows))}: look why.")
    anime = {}
    for slug, episodes in shows.items():
        if sorted(episodes) != list(range(1, len(episodes) + 1)):
            raise SystemExit(f"{slug}: its episodes aren't counted through from 1.")
        filler = sorted(n for n, kind in episodes.items() if kind == "filler")
        if filler:
            anime.update(split(slug, len(episodes), filler))
    about = {
        "source": "FillerLists and its sources: https://fillerlists.com/data and https://fillerlists.com/terms#data-credits",
        "license": "CC BY-SA 4.0: https://creativecommons.org/licenses/by-sa/4.0/",
        "changes": "Only the numbers of the filler episodes, by the anime's id on AniList and counted from its first episode",
    }
    about["tvdb"] = sorted(tvdb for tvdb, _ in IDS.values())
    about["tmdb"] = sorted(tmdb for _, tmdb in IDS.values())
    lines = [f"  {json.dumps(k)}: {json.dumps(v)}" for k, v in about.items()]
    each = [f"    {json.dumps(k)}: {json.dumps(v)}" for k, v in anime.items()]
    OUT.write_text("{\n" + ",\n".join(lines) + ',\n  "anime": {\n' + ",\n".join(each) + "\n  }\n}\n", encoding="utf-8")
    print(f"{sum(len(a['filler']) for a in anime.values())} filler episodes in {len(anime)} anime")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    main(sys.argv[1])
