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

# With a name of its own, because macOS otherwise leaves out TMPDIR.
reports="$(mktemp -d "${TMPDIR:-/tmp}/kuragari-tests.XXXXXX")"
result="$reports/tests.xcresult"

# The report's place, then what to run.
run_tests() {
    xcodebuild test -quiet \
        -project ios/Kuragari.xcodeproj -scheme Kuragari \
        -destination "platform=iOS Simulator,id=$id" -resultBundlePath "$1" \
        -parallel-testing-enabled NO "${@:2}"
}

only=("-only-testing:KuragariTests${1:+/$1}")
touch "$reports/started"
if ! run_tests "$result" "${only[@]}"; then
    # Apple's simulator sometimes shuts down in the middle of a test, mostly on GitHub's Macs
    # (github.com/actions/runner-images/issues/14946). Only then what failed gets a second try.
    crash="$(find "$HOME/Library/Logs/DiagnosticReports" -name 'SimLaunchHost*' -newer "$reports/started" 2>/dev/null | head -n 1)"
    if [ -z "$crash" ]; then exit 1; fi

    failed=()
    summary="$reports/summary.json"
    xcrun xcresulttool get test-results summary --path "$result" >"$summary" || true
    while name="$(plutil -extract "testFailures.${#failed[@]}.testIdentifierString" raw -o - "$summary" 2>/dev/null)"; do
        # Not a test: Xcode gave up, so others may not have run either.
        if [[ "$name" != */* ]]; then failed=(); break; fi
        failed+=("-only-testing:KuragariTests/$name")
    done
    if [ ${#failed[@]} -gt 0 ]; then only=("${failed[@]}"); fi

    echo "The simulator itself crashed ($(basename "$crash")). Running again: ${only[*]#-only-testing:}"
    xcrun simctl bootstatus "$id" -b >/dev/null
    result="$reports/again.xcresult"
    run_tests "$result" "${only[@]}"
fi

# Xcode is also content when there was nothing to run, as after a typo.
passed="$(xcrun xcresulttool get test-results summary --path "$result" | plutil -extract passedTests raw -o - -)"
if [ "${passed:-0}" -eq 0 ]; then
    echo "No tests were run." >&2
    exit 1
fi
echo "$passed tests passed."
