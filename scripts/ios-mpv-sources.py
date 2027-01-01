#!/usr/bin/env python3
"""Packs the source code of the video player inside the iPhone app, which the
GPL asks for: our copy of MPVUI at the version Xcode uses, with its patches and build
scripts, the mpv, FFmpeg and other libraries it builds, and those it takes
ready-made from MPVKit, with MPVKit's build scripts.

    scripts/ios-mpv-sources.py <output .tar>

Its Build/Inputs.lock.json says what is in its build. When it takes another
version of a ready-made library, this stops until PREBUILT below has it: look
the version up in Sources/BuildScripts/XCFrameworkBuild/main.swift of MPVKit's
repository.
"""

import json
import re
import subprocess
import sys
import tarfile
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RESOLVED = ROOT / "ios/Kuragari.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved"

# What MPVKit built, by the name and version in the player's list: where the source
# is, and its commit or tag. MPVKit names a tag, except for libuavs3d and
# libluajit, where it takes a branch: these are its newest commits on the day of
# MPVKit's release.
PREBUILT = {
    ("openssl", "3.3.5"): [("https://github.com/openssl/openssl", "f10934c46fef092d04788f01fd0a4eafe3ef715f")],
    ("gmp", "3.8.11"): [("https://github.com/alisw/GMP", "2bbd52703e5af82509773264bfbd20ff8464804f")],
    ("nettle", "3.8.11"): [("https://github.com/gnutls/nettle", "b8c841dc3278dec0812365f02370b41ea9d4ddee")],
    ("libunibreak", "0.17.5"): [("https://github.com/adah1972/libunibreak", "304585d8e2d63187507368d612c3d5fff1486368")],
    ("libfreetype", "0.17.5"): [("https://github.com/freetype/freetype", "0a0221a1347e2f1e07c395263540026e9a0aa7c7")],
    ("libfribidi", "0.17.5"): [("https://github.com/fribidi/fribidi", "68162babff4f39c4e2dc164a5e825af93bda9983")],
    ("libharfbuzz", "0.17.5"): [("https://github.com/harfbuzz/harfbuzz", "b0ffab42d473eb380ad0fcf42730e0f1868cbc97")],
    ("libass", "0.17.5"): [("https://github.com/libass/libass", "4a05d8127f525943ebf45fdc6497c9e665947f0d")],
    ("libsmbclient", "4.15.13-2512"): [("https://github.com/samba-team/samba", "861b4f9fde0128609abcb4eafce6192fbf0a959a")],
    ("libbluray", "1.4.0"): [("https://code.videolan.org/videolan/libbluray.git", "1.4.0")],
    ("libuavs3d", "1.2.1-fix"): [("https://github.com/uavs3/uavs3d", "0e20d2c291853f196c68922a264bcd8471d75b68")],
    ("libdovi", "3.3.2"): [("https://github.com/quietvoid/dovi_tool", "4fd2b2235c9f93582dd4a00e65ee34a07800afd7")],
    ("vulkan", "1.4.2"): [("https://github.com/KhronosGroup/MoltenVK", "db66022459ffb663aa2b50f6b018bc2e124f5edf")],
    ("libshaderc", "2026.1.0"): [("https://github.com/google/shaderc", "301b4ede53d59b68bf55f95bb26412d9233c8187")],
    ("lcms2", "2.18.0"): [("https://github.com/mm2/Little-CMS", "35b57af4e1a4d6d7a40ba188f9f4efb7857ff511")],
    ("libplacebo", "7.360.1"): [
        ("https://github.com/haasn/libplacebo", "cee9b076f2c63104ccfd497fa79c39a867293ec4"),
        ("https://github.com/KhronosGroup/SPIRV-Cross", "2c32b6bf86f3c4a5539aa1f0bacbd59fe61759cf"),
    ],
    ("libdav1d", "1.5.3"): [("https://github.com/videolan/dav1d", "b546257f770768b2c88258c533da38b91a06f737")],
    ("libuchardet", "0.0.8"): [("https://gitlab.freedesktop.org/uchardet/uchardet.git", "v0.0.8")],
    ("libluajit", "2.1.0-fix"): [("https://github.com/LuaJIT/LuaJIT", "2460b3ff93a1c955de3d62cfc825de7d68dc272e")],
}
# Used by MPVKit's build scripts, from its main branch.
BUILD_SHARED = ("https://github.com/mpvkit/BuildShared", "9a88248ae6e676be167535751d339f929b60e70a")

README = """The source code of the video player inside Kuragari for iPhone.

kuragari-     the player, a copy of MPVUI with a newer FFmpeg, with its
player-*      patches and build scripts (Build/BUILD.md says how to build it)
mpv, FFmpeg   what the player builds, before its patches
gnutls,       what the player builds as it is
libtasn1
*-build       MPVKit's scripts for the libraries it builds ahead of time
the rest      those libraries, each with the parts it includes from others

MoltenVK and shaderc name the exact versions of the parts they download while
building in ExternalRevisions and DEPS.
Kuragari's own source code: https://github.com/everybodydies/kuragari
"""


def download(url, path):
    # Not urllib: the Python from python.org knows no certificates until its
    # "Install Certificates" was run.
    subprocess.run(["curl", "-fsSL", "--retry", "3", "--connect-timeout", "30", "-o", path, url], check=True)


def archive_url(repository, commit):
    if not repository.startswith("https://github.com/"):
        raise SystemExit(f"Don't know how to download a commit from {repository}")
    return f"{repository.removesuffix('.git')}/archive/{commit}.tar.gz"


def nameless(member):
    """Without the name of the user who packs it."""
    member.uid = member.gid = 0
    member.uname = member.gname = ""
    return member


def pack_repository(repository, ref, folder):
    """The repository at that commit or tag, with its submodules, which
    GitHub's own archives leave out."""
    name = f"{repository.removesuffix('.git').rsplit('/', 1)[1]}-{ref[:12]}"
    with tempfile.TemporaryDirectory() as work:
        def git(*arguments):
            subprocess.run(["git", "-C", work, *arguments], check=True)

        git("init", "-q")
        git("fetch", "-q", "--depth", "1", repository, ref)
        git("-c", "advice.detachedHead=false", "checkout", "-q", "FETCH_HEAD")
        # Some submodules have addresses relative to the repository's own.
        git("remote", "add", "origin", repository)
        # OpenSSL's are only for its tests, and large.
        if repository != "https://github.com/openssl/openssl":
            git("submodule", "--quiet", "update", "--init", "--recursive", "--depth", "1")
        with tarfile.open(folder / f"{name}.tar.gz", "w:gz") as archive:
            archive.add(work, arcname=name, filter=lambda m: None if Path(m.name).name == ".git" else nameless(m))
    return name


def prebuilt(dependencies):
    """Repositories of the ready-made libraries, and of MPVKit's scripts."""
    unknown = [f"{d['id']} {d['version']}" for d in dependencies if (d["id"], d["version"]) not in PREBUILT]
    if unknown:
        raise SystemExit(f"PREBUILT doesn't have: {', '.join(unknown)}")
    libraries, scripts = [], {}
    for dependency in dependencies:
        libraries += PREBUILT[dependency["id"], dependency["version"]]
        repository, tag = re.fullmatch(r"(.+)/releases/download/([^/]+)/.+", dependency["url"]).groups()
        scripts[repository] = tag
    return libraries, scripts


def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    pins = json.loads(RESOLVED.read_text(encoding="utf-8"))["pins"]
    player = next(pin for pin in pins if pin["identity"] == "kuragari-player")
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        first = folder / f"kuragari-player-{player['state']['version']}.tar.gz"
        download(archive_url(player["location"], player["state"]["revision"]), first)
        with tarfile.open(first) as archive:
            member = next(m for m in archive if m.name.endswith("/Build/Inputs.lock.json"))
            lock = json.load(archive.extractfile(member))
        dependencies = lock["apple"]["dependencies"]
        libraries, scripts = prebuilt([d for d in dependencies if d["kind"] == "prebuilt-sdk"])
        # The others are the source code itself, which the player builds.
        for dependency in dependencies:
            if dependency["kind"] != "prebuilt-sdk":
                download(dependency["url"], folder / dependency["url"].rsplit("/", 1)[1])
        for source in lock["sources"]:
            download(archive_url(source["url"], source["commit"]), folder / f"{source['id']}-{source['commit'][:12]}.tar.gz")
        for repository, tag in scripts.items():
            download(archive_url(repository, f"refs/tags/{tag}"), folder / f"{repository.rsplit('/', 1)[1]}-{tag}.tar.gz")
        with ThreadPoolExecutor(4) as pool:
            for name in pool.map(lambda library: pack_repository(*library, folder), [BUILD_SHARED, *libraries]):
                print(name, flush=True)
        (folder / "README.txt").write_text(README, encoding="utf-8")
        with tarfile.open(sys.argv[1], "w") as packed:
            for file in sorted(folder.iterdir()):
                packed.add(file, arcname=f"bundled-sources/{file.name}", filter=nameless)


if __name__ == "__main__":
    main()
