#!/bin/bash
# Signs the downloads of a drafted release and publishes the release: the Linux
# one, and the iPhone app if the draft has it.
# Only on the maintainer's own computer, because the key is only there:
# docs/RELEASING.md says how it is made and kept.
#
#   scripts/sign-release.sh v0.10.0
#
# It takes the download only if GitHub built it from the commit that it shows, so
# nobody can have swapped the file in the draft. The iPhone app is built on this
# computer, so it has to be the same as the one that scripts/ios-ipa.sh made here
# from that commit.
#
# Needs git, minisign and gh (signed in). KURAGARI_SIGNING_KEY names the key's
# file if it isn't ~/.minisign/kuragari.key.
set -euo pipefail
cd "$(dirname "$0")/.."

stop() {
    echo "error: $*" >&2
    exit 1
}

tag=${1:-}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || stop "say which release, such as v0.10.0"
repo=everybodydies/kuragari
key=${KURAGARI_SIGNING_KEY:-$HOME/.minisign/kuragari.key}
name=kuragari-$tag-linux-x86_64.AppImage
iphone=Kuragari-${tag#v}.ipa
for tool in git minisign gh; do
    command -v "$tool" >/dev/null || stop "this needs $tool"
done
[[ -f $key ]] || stop "there is no key at $key"

# What the build was made from, as GitHub has it now.
git fetch --quiet --no-tags origin "+refs/heads/main:refs/remotes/origin/main" "+refs/tags/$tag:refs/kuragari/signing"
commit=$(git rev-parse 'refs/kuragari/signing^{commit}')
git merge-base --is-ancestor "$commit" origin/main || stop "$tag isn't a commit of main"

[[ $(gh release view "$tag" --repo "$repo" --json isDraft --jq .isDraft) == true ]] ||
    stop "$tag isn't a draft. Only a release that nobody has yet can be signed."
files=$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name')
if grep -q '\.ipa$' <<<"$files"; then
    [[ $(grep '\.ipa$' <<<"$files") == "$iphone" ]] || stop "the draft has another iPhone app than $iphone"
    [[ -f target/ios-ipa/$iphone ]] || stop "the draft has $iphone, but it isn't in target/ios-ipa here to compare"
    built=$(cat target/ios-ipa-commit 2>/dev/null || true)
    [[ $built == "$commit" ]] || stop "$iphone was built from ${built:-an unknown commit}, not from $commit. Check out $tag and run scripts/ios-ipa.sh again."
elif [[ -f target/ios-ipa/$iphone ]]; then
    stop "$iphone isn't in the draft. Upload it (docs/RELEASING.md), or delete it from target/ios-ipa to leave it out."
else
    iphone=
fi
before=$(gh release list --repo "$repo" --exclude-drafts --exclude-pre-releases --limit 1 --json tagName --jq '.[].tagName')

# The keys that the apps out there know, or for the first release its own.
from=$commit
if [[ -n $before ]]; then
    git fetch --quiet --no-tags origin "+refs/tags/$before:refs/kuragari/before"
    from=$(git rev-parse 'refs/kuragari/before^{commit}')
fi
known=$(git show "$from:src/updates/signature.rs" | sed -n '/^const KEYS/,/;$/p' | grep -o '"RW[^"]*"' | tr -d '"' || true)
[[ -n $known ]] || stop "${before:-$tag} has no key in src/updates/signature.rs, so its app would refuse every update"

echo "Kuragari $tag, built from $commit. New since ${before:-the start}:"
echo
if [[ -n $before ]]; then
    git --no-pager log --oneline "$from..$commit"
    changes=compare/$before...$tag
else
    git --no-pager log --oneline -n 30 "$commit"
    changes=commits/$tag
fi
echo
echo "Your signature says that all of this is yours. Look through it first:"
echo "https://github.com/$repo/$changes"
read -r -p "Sign $name${iphone:+ and $iphone}, and publish $tag? Type yes: " answer
[[ $answer == yes ]] || stop "nothing was signed"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --repo "$repo" --pattern "$name" --dir "$work"
gh attestation verify "$work/$name" --repo "$repo" \
    --signer-workflow "$repo/.github/workflows/release.yml" --signer-digest "$commit" \
    --source-ref "refs/tags/$tag" --source-digest "$commit" --deny-self-hosted-runners >/dev/null ||
    stop "GitHub has no proof that it built this file from $commit. Don't sign it by hand either: find out why."
names=("$name")
if [[ $iphone ]]; then
    gh release download "$tag" --repo "$repo" --pattern "$iphone" --dir "$work"
    cmp -s "$work/$iphone" "target/ios-ipa/$iphone" || stop "$iphone in the draft isn't the one built here. Nothing was signed."
    names+=("$iphone")
fi

# The name is signed too: the app takes the file for this version only.
for file in "${names[@]}"; do
    minisign -S -s "$key" -m "$work/$file" -x "$work/$file.minisig" -t "$file"
done
# Base64 for "ED", the only format that the app and the install script take. An
# old minisign makes another one.
[[ $(sed -n 2p "$work/$name.minisig") == RU* ]] || stop "this minisign is too old. Nothing was published."

fits=
for public in $known; do
    if minisign -V -q -P "$public" -m "$work/$name" -x "$work/$name.minisig" 2>/dev/null; then fits=yes; fi
done
[[ $fits ]] || stop "the apps out there don't know this key, so they would refuse $tag. Nothing was published."

gh release upload "$tag" "$work"/*.minisig --repo "$repo" --clobber
gh release edit "$tag" --repo "$repo" --draft=false
echo "Kuragari $tag is signed and published."
