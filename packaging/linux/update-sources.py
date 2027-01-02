#!/usr/bin/env python3
"""Fills in the checksums in sources.txt after addresses in it were changed.

    packaging/linux/update-sources.py [commit to compare with, origin/main if left out]

Renovate only writes new addresses (.github/renovate.json5). This downloads what has
another address than in that commit, and corrects the entries that follow from others:
the placebo-* commits and the two runtime-* libraries. Entries with the same address
keep their checksum, so that an archive that was swapped is still noticed. It stops
when a new FFmpeg doesn't contain the commit that is there now.

pulseaudio's version also stands in build-libs.sh.
"""

import hashlib
import io
import re
import subprocess
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIST = "packaging/linux/sources.txt"
ENTRY = re.compile(r"^([0-9a-f]{64}) (\S+) (\S+)$", re.M)


def git(*args, cwd=ROOT):
    return subprocess.run(["git", *args], cwd=cwd, check=True, text=True, capture_output=True).stdout


def entries(text):
    return {name: (checksum, address) for checksum, name, address in ENTRY.findall(text)}


def download(address):
    try:
        with urllib.request.urlopen(address, timeout=120) as response:
            return response.read()
    except urllib.error.URLError as error:
        stop(f"{address}: {error}")


def placebo_parts(address):
    """The addresses of libplacebo's submodules in the version at this address."""
    repository, tag = re.fullmatch(r"(https://github\.com/.+)/archive/refs/tags/(.+)\.tar\.gz", address).groups()
    with tempfile.TemporaryDirectory() as folder:
        git("init", "-q", cwd=folder)
        git("fetch", "-q", "--depth=1", "--filter=blob:none", repository, f"refs/tags/{tag}", cwd=folder)
        modules = git("show", "FETCH_HEAD:.gitmodules", cwd=folder)
        tree = git("ls-tree", "FETCH_HEAD", "3rdparty/", cwd=folder)
    places = dict(re.findall(r"path = (\S+)\s+url = (\S+)", modules))
    return {
        f"placebo-{path.removeprefix('3rdparty/')}": f"{places[path].removesuffix('.git')}/archive/{commit}.tar.gz"
        for commit, path in re.findall(r"^160000 commit ([0-9a-f]{40})\t(\S+)$", tree, re.M)
    }


def runtime_parts(archive):
    """What the AppImage runtime with this source downloads, with its checksums."""
    with tarfile.open(fileobj=io.BytesIO(archive)) as files:
        name = next(n for n in files.getnames() if n.endswith("/scripts/common/install-dependencies.sh"))
        script = files.extractfile(name).read().decode()
    found = re.findall(r'^wget "?(https://\S+?)"?\necho "([0-9a-f]{64}) ', script, re.M)
    parts = {}
    for address, checksum in found:
        # fuse-3.x is from libfuse/libfuse, the other from vasi/squashfuse.
        parts["runtime-" + address.split("/")[4]] = (checksum, address)
    return parts


def contains(repository, new, old):
    with tempfile.TemporaryDirectory() as folder:
        git("init", "-q", "--bare", cwd=folder)
        git("fetch", "-q", "--filter=tree:0", repository, new, old, cwd=folder)
        return subprocess.run(["git", "merge-base", "--is-ancestor", old, new], cwd=folder).returncode == 0


def stop(why):
    sys.exit(f"update-sources.py: {why}. Nothing was changed.")


def main():
    base = sys.argv[1] if len(sys.argv) > 1 else "origin/main"
    path = ROOT / LIST
    text = path.read_text()
    before, now = entries(git("show", f"{base}:{LIST}")), entries(text)

    def changed(name):
        return name in now and now[name][1] != before.get(name, (None, None))[1]

    for name in now:
        if name in before and not changed(name) and now[name][0] != before[name][0]:
            stop(f"{name} has another checksum at the same address")

    if changed("ffmpeg"):
        repository, new = re.fullmatch(r"(https://\S+)/archive/([0-9a-f]{40})\.tar\.gz", now["ffmpeg"][1]).groups()
        old = re.search(r"[0-9a-f]{40}", before["ffmpeg"][1])[0]
        if not contains(repository, new, old):
            stop(f"FFmpeg {new[:10]} doesn't contain {old[:10]}, so it may lack fixes that we have")

    wanted = {}
    if changed("libplacebo"):
        wanted = {name: (None, address) for name, address in placebo_parts(now["libplacebo"][1]).items()}
        if wanted.keys() != {name for name in now if name.startswith("placebo-")}:
            stop(f"libplacebo now has these parts: {', '.join(wanted)}. Change the list and build-libs.sh")
    archives = {}
    if changed("appimage-runtime"):
        archives["appimage-runtime"] = download(now["appimage-runtime"][1])
        parts = runtime_parts(archives["appimage-runtime"])
        if parts.keys() != {"runtime-libfuse", "runtime-squashfuse"}:
            stop(f"the AppImage runtime now downloads: {', '.join(parts) or 'nothing that this finds'}")
        wanted |= parts
    for name, (_, address) in wanted.items():
        now[name] = (now[name][0], address)

    for name in [name for name in now if changed(name)]:
        address = now[name][1]
        checksum = hashlib.sha256(archives.get(name) or download(address)).hexdigest()
        expected = wanted.get(name, (None,))[0]
        if expected and checksum != expected:
            stop(f"{name} isn't what the AppImage runtime was built with")
        now[name] = (checksum, address)
        print(f"{name}: {before.get(name, ('', 'new'))[1].rpartition('/')[2]} -> {address.rpartition('/')[2]}")

    path.write_text(ENTRY.sub(lambda entry: " ".join([now[entry[2]][0], entry[2], now[entry[2]][1]]), text))


if __name__ == "__main__":
    main()
