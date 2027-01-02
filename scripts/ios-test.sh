#!/usr/bin/env bash
# Runs the iPhone app's tests in a simulator of their own. Needs a Mac with
# Xcode. Run scripts/ios-rust.sh first, and again after changing Rust code.
#
#   scripts/ios-test.sh [suite or test, default all]
#   scripts/ios-test.sh PlayerTests
#
# KURAGARI_TEST_DEVICE is the kind of iPhone, default "iPhone 17".
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -d ios/KuragariKit/KuragariRust.xcframework ]; then
    echo "Run scripts/ios-rust.sh first." >&2
    exit 1
fi

device="${KURAGARI_TEST_DEVICE:-iPhone 17}"
name="Kuragari tests, $device"
id="$(xcrun simctl list devices available | sed -n "s/^ *$name (\([0-9A-F-]*\)) .*/\1/p" | head -n 1)"
if [ -z "$id" ]; then
    id="$(xcrun simctl create "$name" "$device")"
fi

# In a new one Xcode finds no tests until it has set itself up.
xcrun simctl bootstatus "$id" -b >/dev/null

only=()
if [ -n "${1:-}" ]; then only=("-only-testing:KuragariTests/$1"); fi

# With a name of its own, because macOS otherwise leaves out TMPDIR.
result="$(mktemp -d "${TMPDIR:-/tmp}/kuragari-tests.XXXXXX")/tests.xcresult"
# macOS has bash 3, for which an empty list is an unset one.
xcodebuild test -quiet \
    -project ios/Kuragari.xcodeproj -scheme Kuragari \
    -destination "platform=iOS Simulator,id=$id" -resultBundlePath "$result" \
    -parallel-testing-enabled NO ${only[@]+"${only[@]}"}

# Xcode is also content when there was nothing to run, as after a typo.
passed="$(xcrun xcresulttool get test-results summary --path "$result" | plutil -extract passedTests raw -o - -)"
if [ "${passed:-0}" -eq 0 ]; then
    echo "No tests were run." >&2
    exit 1
fi
echo "$passed tests passed."
