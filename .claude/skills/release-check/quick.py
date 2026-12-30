#!/usr/bin/env python3
"""The part of the release check that a script can do. Takes about a minute.

    .claude/skills/release-check/quick.py [--since v0.10.0] [--next 0.11.0]

--since  the version to compare with, usually the newest v* tag, which it takes by itself
--next   the version that is planned, if it is known already

It only reads: no file is changed, nothing is built and no build is started on GitHub.
Each line starts with one of these:

    Wrong    has to be right before the release
    Look at  a script can't tell: read it and decide
    Fine     checked, nothing to do
    Not run  couldn't be checked here, and why. Never count it as fine
"""

import argparse
import importlib.util
import io
import json
import re
import subprocess
import sys
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
# Not ours, or examples on purpose.
NOT_OURS = (".claude/", "THIRD-PARTY-LICENSES.txt", "scripts/licenses-iphone-video.txt", "Cargo.lock")
FOR_USERS = re.compile(r"^(feat|fix|perf|revert)(\([\w-]+\))?!?: |^\w+(\([\w-]+\))?!: ")
wrong = 0


def say(kind, title, lines=(), most=40):
    global wrong
    wrong += kind == "Wrong"
    print(f"{kind:8} {title}")
    lines = list(lines)
    for line in lines[:most]:
        print(f"           {line}")
    if len(lines) > most:
        print(f"           and {len(lines) - most} more")


def run(*command, seconds=60):
    """The finished command, or None if the program isn't there or takes too long."""
    try:
        return subprocess.run(command, cwd=ROOT, capture_output=True, encoding="utf-8", errors="replace", timeout=seconds)
    except (FileNotFoundError, subprocess.TimeoutExpired):
        return None


def git(*args):
    """The lines git prints. What it can't do ends the check: an empty answer would look like "nothing found"."""
    done = run("git", *args)
    # 1 is only "no" or "none", for example of git grep.
    if not done or done.returncode > 1:
        sys.exit(f"git {args[0]} didn't work, so the check stops here: {done.stderr.strip() if done else 'no git, or too slow'}")
    return done.stdout.splitlines()


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def locked():
    """Name and version of everything in Cargo.lock. Not with tomllib: the Python that comes with Xcode is too old for it."""
    return set(re.findall(r'^name = "(.+)"\nversion = "(.+)"', read("Cargo.lock"), re.M))


def numbers(version):
    main, _, beta = version.removeprefix("v").partition("-")
    # A beta comes before its release.
    return [int(n) for n in re.findall(r"\d+", main)], not beta, [int(n) for n in re.findall(r"\d+", beta)]


def github(path):
    """An answer of GitHub, or None. `gh api` works where `gh pr` may not."""
    done = run("gh", "api", path)
    if not done or done.returncode:
        return None
    return json.loads(done.stdout)


def repository():
    done = run("git", "remote", "get-url", "origin")
    found = done and re.search(r"([\w.-]+/[\w.-]+?)(?:\.git)?/?$", done.stdout.strip())
    return found[1] if found else None


def the_commit():
    fetched = run("git", "fetch", "--quiet", "--tags", "origin", "main")
    if not fetched or fetched.returncode:
        say("Not run", "Is this the newest main? git fetch didn't work", fetched.stderr.splitlines()[:5] if fetched else ())
        return
    changed = git("status", "--porcelain")
    behind, ahead = (git("rev-list", "--count", span)[0] for span in ("HEAD..origin/main", "origin/main..HEAD"))
    title = f"This is {git('log', '-1', '--format=%h, %s')[0]}"
    if changed or behind != "0" or ahead != "0":
        say("Look at", f"{title}: {behind} commits behind main, {ahead} ahead, {len(changed)} changed files. Check what will be released")
    else:
        say("Fine", f"{title}: the newest main")


def versions(since, planned):
    cargo = re.search(r'^version = "(.+)"', read("Cargo.toml"), re.M)[1]
    iphone = re.search(r"^MARKETING_VERSION *= *(\S+)", read("ios/Config/Kuragari.xcconfig"), re.M)[1]
    in_lock = {version for name, version in locked() if name == "kuragari"}
    have = f"Cargo.toml {cargo}, iPhone {iphone}, Cargo.lock {', '.join(in_lock)}, last release {since or 'none'}"
    if iphone != cargo.partition("-")[0] or in_lock != {cargo}:
        say("Wrong", f"The version numbers differ: {have}")
    elif planned and planned.removeprefix("v") != cargo:
        say("Look at", f"{planned} still has to be written into the files: {have}")
    elif since and re.match(r"v\d", since) and numbers(cargo) <= numbers(since):
        say("Look at", f"The number wasn't raised yet: {have}")
    else:
        say("Fine", f"Version: {have}")
    version = (planned or cargo).removeprefix("v")
    if since and re.match(r"v\d", since) and numbers(version) <= numbers(since) and planned:
        say("Wrong", f"{version} isn't higher than {since}: nobody would be offered the update")
    if git("tag", "--list", f"v{version}") and planned:
        say("Wrong", f"The tag v{version} exists already")


def change_notes(since, planned):
    spec = importlib.util.spec_from_file_location("changelog", ROOT / "scripts/changelog.py")
    changelog = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(changelog)
    found = changelog.sections(read("CHANGELOG.md"))
    names = [changelog.WAITING, *([planned.removeprefix("v")] if planned else [])]
    text = next((found[n] for n in names if found.get(n)), None)
    if text is None:
        # Already turned into the number, before the tag.
        newest = next(iter(found), "")
        text = found.get(newest) if newest and (not since or newest != since.removeprefix("v")) else None
    commits = [c for c in git("log", "--reverse", "--format=%h %s", f"{since}..HEAD" if since else "HEAD")
               if FOR_USERS.match(c.partition(" ")[2])]
    if not text:
        say("Wrong" if commits or not since else "Look at", "CHANGELOG.md says nothing about this release")
    else:
        order = re.findall(r"^### (.+)$", text, re.M)
        right = [h for h in ("New", "Better", "Fixed") if h in order]
        bad = [f"heading \"{h}\"" for h in order if h not in right]
        if not bad and order != right:
            bad.append("the order is New, Better, Fixed")
        bad += [f"number or address: {l}" for l in text.splitlines() if re.search(r"#\d+|/pull/", l)]
        bad += [f"other word for the app: {l}" for l in text.splitlines()
                if re.search(r"\((?!Linux\)|iPhone\))(desktop|ios|linux|iphone|mac\w*|windows)\)$", l.strip(), re.I)]
        say("Wrong" if bad else "Fine", "How the change notes are written", bad)
    if since:
        lines = len(re.findall(r"^- ", text or "", re.M))
        say("Look at", f"{lines} lines in the change notes, {len(commits)} commits that people may notice. Has each its line?", commits, most=200)
        breaking = [c for c in git("log", "--format=%h %s%n%b", f"{since}..HEAD")
                    if re.match(r"\w+ \w+(\([\w-]+\))?!: |BREAKING[ -]CHANGE: ", c)]
        if breaking:
            say("Look at", "People lose something or have to do something. Do the change notes say so?", breaking)
    else:
        say("Look at", "No release before this one: read the change notes against docs/FEATURES.md")


def documents():
    done = run(sys.executable, "scripts/docs-check.py")
    if not done:
        return say("Not run", "scripts/docs-check.py")
    bad = [l for l in done.stdout.splitlines() if l.startswith("Wrong")]
    say("Wrong" if done.returncode else "Fine", "scripts/docs-check.py", bad or done.stderr.splitlines()[-3:])
    rows = (run(sys.executable, "scripts/docs-check.py", "--old") or done).stdout.splitlines()[1:6]
    say("Look at", "Read these next to their code (changes to the code since, day, document)", [r.strip() for r in rows])


def licenses():
    # The iPhone app's video player has a list of its own further down.
    part = read("THIRD-PARTY-LICENSES.txt").partition("\nLibraries\n---------\n")[2]
    part = re.split(r"\n-{5,}\n|\n={5,}\n", part)[0]
    listed = set(re.findall(r"^([\w-]+) (\d\S*) - .+ - http", part, re.M))
    if not listed:
        return say("Not run", "THIRD-PARTY-LICENSES.txt looks different now: correct this script")
    gone = sorted(f"{n} {v}" for n, v in listed - locked())
    if gone:
        say("Wrong", "THIRD-PARTY-LICENSES.txt is old, run scripts/licenses.sh. It names what isn't used any more:", gone)
        return
    # What was only added can't be told from what is only for tests.
    say("Fine", "THIRD-PARTY-LICENSES.txt names nothing that is gone. scripts/licenses.sh shows whether something is missing")


def known_holes():
    done = run("cargo", "audit", "--json", seconds=300)
    try:
        found = json.loads(done.stdout)
    except (AttributeError, ValueError):
        say("Not run", "Known holes in the Rust libraries: needs cargo-audit, ready-made from the releases of github.com/rustsec/rustsec or with `cargo install cargo-audit --locked`")
    else:
        holes = [f"{v['advisory']['id']} {v['package']['name']} {v['package']['version']}: {v['advisory']['title']}"
                 for v in found["vulnerabilities"]["list"]]
        say("Wrong" if holes else "Fine", "Known holes in the Rust libraries (cargo audit)", holes)
        notes = [f"{kind}: {n['package']['name']} {n['package']['version']}, {(n.get('advisory') or {}).get('title', '')}"
                 for kind, some in found.get("warnings", {}).items() for n in some]
        if notes:
            say("Look at", "Not holes, but worth knowing", notes)
    bundled = []
    for line in read("packaging/linux/sources.txt").splitlines():
        if line and not line.startswith("#"):
            _, name, address = line.split()
            bundled.append(f"{name}: {address.rpartition('/')[2]}")
    say("Look at", "In the Linux download: look for security fixes on the web, video and network parts first", bundled)
    video = read("scripts/licenses-iphone-video.txt")
    say("Look at", "In the iPhone app's video player: the same", re.findall(r"^(\S.*?) - .+ - http", video, re.M))


def without_tests_and_comments(path, text):
    if path.endswith(".rs"):
        text = re.split(r"^#\[cfg\(test\)\]\s*\nmod \w+ \{", text, flags=re.M)[0]
    return "\n".join(l for l in text.splitlines() if not re.match(r"\s*(//|/\*|\*)", l))


def addresses_in(commit):
    """The servers that the code of both apps names, with a file for each."""
    found = {}
    # All files in one go: asking git for each takes a minute.
    packed = subprocess.run(["git", "archive", commit, "src", "ui", "crates", "ios/Kuragari"], cwd=ROOT, capture_output=True, check=True)
    files = tarfile.open(fileobj=io.BytesIO(packed.stdout))
    for file in files:
        path = file.name
        if not path.endswith((".rs", ".slint", ".swift")) or re.search(r"(^|/)tests?/|(^|[/_])tests?\.rs$|(^|/)Demo/|src/bin/ui-preview", path):
            continue
        text = without_tests_and_comments(path, files.extractfile(file).read().decode())
        for host in re.findall(r"https?://([a-z0-9-]+(?:\.[a-z0-9-]+)+)", text):
            if not re.search(r"(^|\.)(example(\.\w+)?|local|test|arpa|invalid)$", host):
                found.setdefault(host, path)
    return found


def privacy(since):
    now = addresses_in("HEAD")
    if since:
        before = addresses_in(since)
        new = [f"{host}, in {now[host]}" for host in sorted(now.keys() - before.keys())]
        gone = [f"{host}, no longer there" for host in sorted(before.keys() - now.keys())]
        say("Look at" if new or gone else "Fine", "Servers in the code since the last release. Does docs/PRIVACY.md say who is asked, and for what?", new + gone)
    else:
        say("Look at", "Servers in the code. Does docs/PRIVACY.md say who is asked, and for what?",
            [f"{host}, in {path}" for host, path in sorted(now.items())], most=80)
    if since:
        sends = r"Client::(new|builder)|URLRequest\(|URLSession|user-agent|http-header"
        senders = {f for f in git("grep", "-lE", sends, "--", "*.rs", "*.swift") if "/tests" not in f}
        # Their neighbours write what goes into the requests.
        crates = {f.partition("/src/")[0] + "/src" for f in senders if f.startswith("crates/")}
        changed = git("diff", "--stat=160", f"{since}..HEAD", "--", "docs/PRIVACY.md", *sorted(senders | crates))
        say("Look at" if changed else "Fine", "What talks to servers changed here: does it send something new?", changed[:-1])


def saved_data(since):
    def steps(text):
        listed = text.partition("const MIGRATIONS")[2].partition("\n];")[0]
        listed = re.sub(r"^\s*//.*$", "", listed, flags=re.M)
        return [" ".join(s.split()) for s in re.findall(r'^ {4}"(.*?)",$', listed, re.M | re.S)]

    now = steps(read("crates/store/src/lib.rs"))
    here = len(now)
    if not since:
        say("Look at", f"{here} steps change the database. No release before this one: what do the builds that people have use?")
        return
    before = steps("\n".join(git("show", f"{since}:crates/store/src/lib.rs")))
    then = len(before)
    if now[:then] != before:
        say("Wrong", f"A step that {since} has already done was changed or taken out. Whoever updates doesn't get the change: it needs a step of its own")
    # A renamed or retyped field of a saved struct loses it, so every changed file with one counts.
    files = [f if (ROOT / f).exists() else f"{f} (taken out)"
             for f in git("diff", "--name-only", "--no-renames", f"{since}..HEAD", "--", "crates/*.rs", "src/*.rs")
             if f.startswith("crates/store/") or f == "src/old_name.rs" or not (ROOT / f).exists() or "Deserialize" in read(f)]
    say("Look at", f"The database has {here} steps, {then} in {since}. Is what the last version saved still read? Where it may have changed:", files)


def private_things(since):
    patterns = {
        "link to a chat or session": r"claude\.ai/(?:code/|chat/|share/)\S+",
        "path of a computer": r"(?:/Users|/home)/(?!u\d|user\b|you\b|me\b|runner\b|name\b|kj\b)[a-z][\w.-]+/",
        "email address": r"\b[\w.+-]+@(?!users\.noreply\.github\.com|noreply|example|anthropic|x\.org)[\w-]+\.(?:com|net|org|de|io|me)\b",
    }
    found = []
    for name, pattern in patterns.items():
        for line in git("grep", "-nIP", pattern, "--", ".", *(f":!{p}" for p in NOT_OURS)):
            path, number, text = line.split(":", 2)
            found.append(f"{path}:{number}: {name}: {re.search(pattern, text)[0][:80]}")
        for line in git("log", "--format=%h %B", f"{since}..HEAD" if since else "HEAD"):
            if hit := re.search(pattern, line):
                found.append(f"commit message: {name}: {hit[0][:80]}")
    say("Look at" if found else "Fine", "Links to chats, paths and email addresses in files and commit messages", found)
    loose = [l for l in git("grep", "-nE", r"uses: *[^ ]+@", "--", ".github/workflows") if not re.search(r"@[0-9a-f]{40}\b", l)]
    say("Wrong" if loose else "Fine", "Every action of the build is named by its commit", loose)


def on_github(since):
    name = repository()
    pulls = name and github(f"repos/{name}/pulls?state=open&per_page=100")
    if not isinstance(pulls, list):
        return say("Not run", "Open pull requests and the last build: GitHub can't be asked from here (gh)")
    say("Look at" if pulls else "Fine", "Open pull requests: in, or later?",
        [f"{p['number']}{' (draft)' if p['draft'] else ''}: {p['title']}" for p in pulls])
    issues = github(f"repos/{name}/issues?state=open&labels=bug&per_page=100")
    if isinstance(issues, list):
        bugs = [f"{i['number']}: {i['title']}" for i in issues if "pull_request" not in i]
        say("Look at" if bugs else "Fine", "Open bug reports", bugs)
    # The closed ones can be read by everybody, too.
    every, page = [], 1
    while (more := github(f"repos/{name}/pulls?state=all&per_page=100&page={page}")):
        every += more
        page += 1
    linked = [f"{p['number']} ({p['state']}): {p['title']}" for p in every if re.search(r"claude\.ai/(code|chat|share)/\w", p["body"] or "")]
    if more is None:
        say("Not run", "Links to sessions in all pull requests: GitHub stopped answering", linked)
    else:
        say("Look at" if linked else "Fine", f"Links to a session in the text of all {len(every)} pull requests", linked)
    runs = github(f"repos/{name}/actions/workflows/release.yml/runs?per_page=1")
    if runs and not runs.get("workflow_runs"):
        say("Look at", "GitHub has never built it in this repository")
    elif runs:
        last = runs["workflow_runs"][0]
        say("Look at", f"The last build on GitHub: {last['head_sha'][:7]}, {last['conclusion'] or last['status']} on {last['head_branch']}, {last['created_at'][:10]}")


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--since")
    ask.add_argument("--next")
    given = ask.parse_args()
    the_commit()
    since = given.since
    if since and not run("git", "rev-parse", "--verify", "--quiet", f"{since}^{{commit}}").stdout.strip():
        sys.exit(f"There is no {since} here")
    if not since:
        tags = [t for t in git("tag", "--list", "v*", "--merged", "HEAD") if "-" not in t]
        # A tag whose build failed was never released.
        released = github(f"repos/{repository()}/releases?per_page=100")
        if isinstance(released, list):
            out = {r["tag_name"] for r in released if not r["draft"]}
            never = [t for t in tags if t not in out]
            if never:
                say("Look at", "Tags without a published release, so not taken as the last version", never)
            tags = [t for t in tags if t in out]
        since = max(tags, key=numbers, default=None)
    versions(since, given.next)
    change_notes(since, given.next)
    documents()
    licenses()
    known_holes()
    privacy(since)
    saved_data(since)
    private_things(since)
    on_github(since)
    print(f"\n{wrong} wrong. This is only the part that a script can check.")
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    main()
