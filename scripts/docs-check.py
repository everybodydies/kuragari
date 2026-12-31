#!/usr/bin/env python3
"""Checks that the documents still fit the code. Runs in a second, on your computer only.

    scripts/docs-check.py          before each commit
    scripts/docs-check.py --old    before a release: which documents to read again

The first one fails on dead links, on files and names that are gone from the code, on
documents that are too long or that no table names, and on switches of ui-preview that
nothing explains, and on links to Claude chats (private-links.py). It also names the documents whose code you changed without changing them.
That is only a hint: a document that is still right stays as it is.

The code of a document is what its "Code:" line names.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LONGEST = 20_000
MAY_BE_LONGER = {"docs/BOTH-APPS.md"}
AGENTS_LINES = 200
PREVIEW = "src/bin/ui-preview.rs"
# Where the code is, and what in it isn't ours or isn't text.
CODE = ("src/", "ui/", "crates/", "ios/", "scripts/", "packaging/", ".github/")
PATH = r"(?:src|ui|crates|ios|scripts|docs|packaging)/[\w./-]*"
# In the documents on purpose, though not in the repository.
NOT_HERE = {"docs/adr/", "ios/Config/Local.xcconfig"}
# The other skills were taken over unchanged from others.
OUR_SKILLS = ("break-ui", "bug-hunt", "consistency-check", "diagnosing-bugs", "interrupt-ui", "release-check", "rust-testing")


def git(*args):
    done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, encoding="utf-8")
    return done.stdout.splitlines() if done.returncode == 0 else []


def without_code_blocks(text):
    return re.sub(r"^ *```.*?^ *```", "", text, flags=re.S | re.M)


def headings(text):
    """What a link can point at, the way GitHub names it."""
    found = set()
    for line in re.findall(r"^#+ (.*)$", without_code_blocks(text), re.M):
        line = re.sub(r"\[([^]]*)\]\([^)]*\)", r"\1", line).strip().lower()
        name = re.sub(r"[^\w\- ]", "", line).replace(" ", "-")
        number, unique = 0, name
        while unique in found:
            number += 1
            unique = f"{name}-{number}"
        found.add(unique)
    return found


def code_of(text):
    """The files and folders that the document's "Code:" line names."""
    line = re.search(r"^Code: (.+(?:\n.+)*)", text, re.M)
    return re.findall(r"`([^`]+)`", line[1]) if line else []


def covers(places, file):
    return any(file == p or (p.endswith("/") and file.startswith(p)) for p in places)


def dead_links(docs):
    for doc, text in docs.items():
        for link in re.findall(r"\]\(([^)\s]+)\)", without_code_blocks(text)):
            if re.match(r"[a-z]+:", link):
                continue
            path, _, heading = link.partition("#")
            target = (ROOT / doc).parent / path if path else ROOT / doc
            if not target.exists():
                yield f"{doc}: the link to {link} leads nowhere"
            elif heading and target.suffix == ".md":
                if heading not in headings(target.read_text(encoding="utf-8")):
                    yield f"{doc}: {path or 'this file'} has no heading #{heading}"


def gone_files(docs):
    for doc, text in docs.items():
        for path in sorted(set(re.findall(rf"`({PATH})`", text)) - NOT_HERE):
            if not (ROOT / path).exists():
                yield f"{doc}: {path} doesn't exist"


def gone_names(docs, words):
    """Names such as `next_season` or `Client::new`. Other words are too often no code."""
    for doc, text in docs.items():
        if not doc.startswith("docs/"):
            continue
        for name in sorted(set(re.findall(r"`([\w:]+)(?:\(\))?`", without_code_blocks(text)))):
            if "_" not in name.strip("_") and "::" not in name:
                continue
            if any(part and part not in words for part in name.split("::")):
                yield f"{doc}: `{name}` isn't in the code"


def too_long(docs):
    for doc, text in docs.items():
        if doc.startswith("docs/") and doc not in MAY_BE_LONGER and len(text) > LONGEST:
            yield f"{doc}: {len(text)} characters, {LONGEST} at most. Split it by topic"
    lines = docs["AGENTS.md"].count("\n")
    if lines >= AGENTS_LINES:
        yield f"AGENTS.md: {lines} lines, it stays under {AGENTS_LINES}"


def not_in_a_table(docs):
    """A document that nothing names is one that nobody reads."""
    for doc in docs:
        folder, _, name = doc.rpartition("/")
        maps = {"docs/design": "docs/DESIGN.md", "docs/architecture": "docs/ARCHITECTURE.md"}
        if folder in maps:
            if f"{folder[5:]}/{name}" not in docs[maps[folder]]:
                yield f"{doc}: {maps[folder]} doesn't name it"
            if not code_of(docs[doc]):
                yield f"{doc}: has no \"Code:\" line below its title"
        elif folder == "docs" and not any(
            name in text for other, text in docs.items() if other != doc
        ):
            yield f"{doc}: no other document names it"


def unexplained_switches(code):
    text = (ROOT / PREVIEW).read_text(encoding="utf-8")
    top = "\n".join(line for line in text.splitlines() if line.startswith("//!"))
    explained = set(re.findall(r"PREVIEW_\w+", top))
    used = set(re.findall(r"\bPREVIEW_\w+", re.sub(r"^//!.*$", "", code, flags=re.M)))
    for name in sorted(used - explained):
        yield f"{PREVIEW}: the text at its top doesn't explain {name}"
    for name in sorted(explained - used):
        yield f"{PREVIEW}: the text at its top explains {name}, which is gone"


def changed_files():
    """What this branch changed since it left main, committed or not."""
    start = git("merge-base", "HEAD", "origin/main") or ["HEAD"]
    # A moved file counts in the folder it left, too.
    changed = git("diff", "--name-only", "--no-renames", start[0])
    return set(changed + git("ls-files", "-o", "--exclude-standard"))


def hints(docs, changed):
    for doc, text in docs.items():
        # All of src/ says nothing about which document a change belongs to.
        places = [p for p in code_of(text) if p.count("/") > 1 or not p.endswith("/")]
        touched = sorted(f for f in changed if covers(places, f))
        if touched and doc not in changed:
            more = f" and {len(touched) - 1} more" if len(touched) > 1 else ""
            yield f"{doc}: you changed {touched[0]}{more}. Is it still right?"


def old(docs):
    """Documents by how often their code changed since they did."""
    rows = []
    for doc, text in docs.items():
        last = git("log", "-1", "--format=%H %cs", "--", doc)
        if not code_of(text) or not last:
            continue
        commit, day = last[0].split()
        rows.append((len(git("log", "--format=%h", f"{commit}..", "--", *code_of(text))), day, doc))
    print("Changes to the code since the document changed last:")
    for count, day, doc in sorted(rows, key=lambda row: (-row[0], row[1])):
        print(f"{count:4}  {day}  {doc}")


def private_links():
    """Here as well, for whoever hasn't turned on the hooks that run it."""
    check = subprocess.run([sys.executable, ROOT / "scripts/private-links.py"], cwd=ROOT, capture_output=True, text=True)
    return [check.stderr.strip()] if check.returncode else []


def main():
    files = [f for f in git("ls-files", "-co", "--exclude-standard") if (ROOT / f).is_file()]
    docs = {
        f: (ROOT / f).read_text(encoding="utf-8")
        for f in files
        if f.endswith(".md")
        and (not f.startswith(".claude/skills/") or f.split("/")[2] in OUR_SKILLS)
    }
    if sys.argv[1:] == ["--old"]:
        return old(docs)
    if sys.argv[1:]:
        sys.exit(__doc__)

    code = "\n".join(
        (ROOT / f).read_bytes().decode("utf-8", "ignore")
        for f in files
        if (f.startswith(CODE) or f in ("Cargo.toml", "build.rs"))
        and f != "scripts/docs-check.py"
        and not f.endswith((".md", ".png", ".jpg", ".ttf", ".mkv", ".svg"))
    )
    words = set(re.findall(r"\w+", code))
    wrong = [
        *dead_links(docs),
        *gone_files(docs),
        *gone_names(docs, words),
        *too_long(docs),
        *not_in_a_table(docs),
        *unexplained_switches(code),
        *private_links(),
    ]
    for line in hints(docs, changed_files()):
        print(f"Look at   {line}")
    for line in wrong:
        print(f"Wrong     {line}")
    if wrong:
        sys.exit(1)
    print("The documents fit the code.")


if __name__ == "__main__":
    main()
