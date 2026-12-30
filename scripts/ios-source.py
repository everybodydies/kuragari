#!/usr/bin/env python3
"""Adds a released iPhone app file to ios/source.json, the address people add
in Feather (AltStore and SideStore read the same format).

    scripts/ios-source.py Kuragari-0.9.0.ipa [--date 2027-01-05]

Version, build number, oldest iOS and permissions are read from the file, so
they can't differ from what people download. What is new comes from
CHANGELOG.md. The file has to be on the GitHub
release named after its version (v0.9.0), under the same name.
Format: https://faq.altstore.io/developers/make-a-source
"""

import argparse
import datetime
import hashlib
import json
import plistlib
import re
import sys
import zipfile
from pathlib import Path

import changelog

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "ios" / "source.json"
RELEASES = "https://github.com/everybodydies/kuragari/releases/download"


def read_info(ipa):
    """The app's Info.plist, from inside the .ipa."""
    with zipfile.ZipFile(ipa) as archive:
        names = [n for n in archive.namelist() if re.fullmatch(r"Payload/[^/]+\.app/Info\.plist", n)]
        if len(names) != 1:
            raise ValueError(f"{ipa} isn't an app file: it has {len(names)} apps in it")
        return plistlib.loads(archive.read(names[0]))


def number(entry):
    return tuple(int(part) for part in entry["version"].split("."))


def add_version(source, info, ipa_name, size, sha256, notes, date):
    """Lists this version by its number: signing apps take the first one as the
    newest. The same version again replaces its entry."""
    app = source["apps"][0]
    if info["CFBundleIdentifier"] != app["bundleIdentifier"]:
        raise ValueError(f"{ipa_name} is {info['CFBundleIdentifier']}, not {app['bundleIdentifier']}")
    version = info["CFBundleShortVersionString"]
    if not re.fullmatch(r"\d+(\.\d+)*", version):
        raise ValueError(f"{version} isn't a finished version. Betas stay out: signing apps would offer them to everyone")
    entry = {
        "version": version,
        "buildVersion": info["CFBundleVersion"],
        "date": date,
        "localizedDescription": notes,
        "downloadURL": f"{RELEASES}/v{version}/{ipa_name}",
        "size": size,
        # AltStore compares it with what arrived.
        "sha256": sha256,
        "minOSVersion": info["MinimumOSVersion"],
    }
    others = [v for v in app["versions"] if v["version"] != version]
    app["versions"] = sorted([entry, *others], key=number, reverse=True)
    if app["versions"][0] is not entry:
        return
    # The older form of the same. Feather's own source has both.
    app.update(version=version, versionDate=date, size=size, downloadURL=entry["downloadURL"])
    app["appPermissions"] = {
        "entitlements": [],
        "privacy": {k: v for k, v in sorted(info.items()) if re.fullmatch(r"NS\w+UsageDescription", k)},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("ipa", type=Path)
    parser.add_argument("--notes", help="what is new, shown in Feather, instead of the text from CHANGELOG.md")
    parser.add_argument("--date", type=datetime.date.fromisoformat, default=datetime.date.today())
    parser.add_argument("--source", type=Path, default=SOURCE)
    args = parser.parse_args()

    source = json.loads(args.source.read_text(encoding="utf-8"))
    try:
        info = read_info(args.ipa)
        notes = args.notes or changelog.plain(changelog.notes(info["CFBundleShortVersionString"]))
        sha256 = hashlib.sha256(args.ipa.read_bytes()).hexdigest()
        add_version(source, info, args.ipa.name, args.ipa.stat().st_size, sha256, notes, args.date.isoformat())
    except (OSError, zipfile.BadZipFile, ValueError, KeyError) as problem:
        sys.exit(f"{args.ipa}: {problem}")
    args.source.write_text(json.dumps(source, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{args.source} has {info['CFBundleShortVersionString']}, newest {source['apps'][0]['version']}")


if __name__ == "__main__":
    main()
