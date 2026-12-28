#!/usr/bin/env python3
"""Prints what CHANGELOG.md says about a version, for GitHub's Releases page.

    scripts/changelog.py v0.9.0

Stops when the version isn't the one in Cargo.toml and
ios/Config/Kuragari.xcconfig, or has no text. scripts/ios-source.py takes the
text for Feather from here. How the file is written: docs/DEVELOPMENT.md.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WAITING = "Not released yet"


def sections(text):
    """The text under each `## ` heading: a version without its day, or WAITING."""
    parts = re.split(r"^## +(.+?) *$", text, flags=re.MULTILINE)[1:]
    return {re.sub(r" \(\d{4}-\d\d-\d\d\)$", "", title): body.strip() for title, body in zip(parts[::2], parts[1::2])}


def one_line_each(text):
    """Joins wrapped lines: GitHub's Releases page and Feather keep every line break."""
    return re.sub(r"(?<=\S)\n[ \t]*(?![-#\s])", " ", re.sub(r"^(#.*)\n(?=\S)", r"\1\n\n", text, flags=re.MULTILINE))


def notes(version, text=None):
    """What is new in this version. A beta (0.10.0-beta.1) has what waits for the
    next release."""
    if text is None:
        text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    title = WAITING if "-" in version else version
    found = sections(text).get(title)
    if not found:
        raise ValueError(f'CHANGELOG.md has no text under "## {title}"')
    return one_line_each(found)


def plain(text):
    """Without Markdown, which Feather would show as it is."""
    text = re.sub(r"^#+ +(.*)\n+", r"\1\n", text, flags=re.MULTILINE)
    text = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", r"\1: \2", text)
    return re.sub(r"\*\*|`", "", text)


def check(version):
    """Both apps have this version."""
    # Not with tomllib: the Python that comes with Xcode is too old for it.
    manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    cargo = re.search(r'^version = "(.+)"', manifest, flags=re.MULTILINE)[1]
    if cargo != version:
        raise ValueError(f"Cargo.toml has version {cargo}, not {version}")
    config = (ROOT / "ios/Config/Kuragari.xcconfig").read_text(encoding="utf-8")
    iphone = re.search(r"^MARKETING_VERSION *= *(\S+)", config, flags=re.MULTILINE)[1]
    if iphone != version.split("-")[0]:
        raise ValueError(f"ios/Config/Kuragari.xcconfig has version {iphone}, not {version.split('-')[0]}")


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    version = sys.argv[1].removeprefix("v")
    try:
        check(version)
        print(notes(version))
    except ValueError as problem:
        sys.exit(str(problem))


if __name__ == "__main__":
    main()
