#!/usr/bin/env python3
"""Goes through the iPhone app in a simulator and brings back pictures and recordings.

    scripts/ios-tour.py [STEPS]            needs a Mac with Xcode, and scripts/ios-rust.sh first
    scripts/ios-tour.py --check [STEPS]    only reads the steps, on any system

STEPS is a file, by default ios/tours/main.txt, or the steps themselves with ";" between them:

    scripts/ios-tour.py "part library; tap Library; wait 1; shot library"

Everything lands in target/ios-tour: a folder for each part with its recording.mp4 and its
pictures, and log.txt, which has the second in the recording at which each step began. After a
step that fails comes the next part, and failed.png and failed.txt show what was there instead.

GitHub does the same on a Mac of its own: .github/workflows/iphone-tour.yml.

The steps, one on each line. A line that starts with # is a note.

    part NAME [ARGUMENTS]     opens the app anew and starts a recording. ARGUMENTS are for its
                              demo (ios/Kuragari/Demo/Demo.swift), "-demo" if there are none.
                              "plain" opens it as it is, signed out
    tap TEXT                  TEXT is on the screen, or the name VoiceOver says. The start or a
                              piece of it is enough. "TEXT #2" is the second one
    tap 0.5,0.3               a place: half of the width, a third of the height
    hold TEXT [for SECONDS]
    swipe up|down|left|right [slowly|fast] [on TEXT]
    drag 0.1,0.5 0.6,0.5 [for SECONDS]    slowly, and then stays there before letting go
    back                      swipes from the left edge
    type TEXT                 into the field that was tapped
    see TEXT                  waits until it's there, 10 seconds at most
    gone TEXT                 waits until it isn't
    wait SECONDS
    shot NAME                 takes a picture
    texts NAME                writes down all texts on the screen and where they are
    turn sideways|upright
    leave                     goes to the Home Screen
    return                    comes back
    restart                   closes the app and opens it again, in the same recording
    run COMMAND               runs something on the Mac, in the repository, and waits for it,
                              10 minutes at most
    start COMMAND             the same, but it keeps running beside the app until the end

KURAGARI_TEST_DEVICE is the kind of iPhone, default "iPhone 17". KURAGARI_TOUR_DEVICE is the
name of a simulator to use instead of the tour's own.
"""

import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target/ios-tour"
ASKS = OUT / "asks"
NUMBER = r"\d+(\.\d+)?"
PLACE = rf"{NUMBER},{NUMBER}"
NAME = r"[\w-]+"
STEPS = {
    "tap": ".+", "hold": ".+", "see": ".+", "gone": ".+", "type": ".+", "run": ".+", "start": ".+",
    "swipe": r"(up|down|left|right)( slowly| fast)?( on .+)?",
    "drag": rf"{PLACE} {PLACE}( for {NUMBER})?",
    "wait": NUMBER, "shot": NAME, "texts": NAME, "turn": "sideways|upright",
    "back": "", "leave": "", "return": "", "restart": "",
}  # fmt: skip


def read(steps):
    """The parts with their steps. Says all that is wrong with them at once."""
    is_file = ";" not in steps and "\n" not in steps and (ROOT / steps).is_file()
    lines = (ROOT / steps).read_text(encoding="utf-8").splitlines() if is_file else re.split(r"[;\n]", steps)
    parts, wrong = [], []
    for number, line in enumerate(lines, 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        what, _, rest = line.partition(" ")
        rest = rest.strip()
        if what == "part":
            name, *arguments = shlex.split(rest) or [""]
            if not re.fullmatch(NAME, name):
                wrong.append(f"{number}: a part needs a name of letters, digits and -: {line}")
            if arguments == ["plain"]:
                arguments = []
            elif not arguments:
                arguments = ["-demo"]
            parts.append({"name": f"{len(parts) + 1}-{name}", "arguments": arguments, "steps": []})
        elif what not in STEPS or not re.fullmatch(STEPS[what], rest):
            wrong.append(f"{number}: not a step: {line}")
        elif not parts:
            wrong.append(f"{number}: comes before the first part: {line}")
        else:
            parts[-1]["steps"].append({"what": what, "rest": rest})
    if wrong or not parts:
        sys.exit("\n".join(wrong or ["There are no steps."]))
    return parts


def simctl(*args):
    return subprocess.run(["xcrun", "simctl", *args], check=True, capture_output=True, text=True).stdout


def simulator():
    """One of its own, so nothing else's settings are in the pictures."""
    kind = os.environ.get("KURAGARI_TEST_DEVICE", "iPhone 17")
    name = os.environ.get("KURAGARI_TOUR_DEVICE", f"Kuragari tour, {kind}")
    for devices in json.loads(simctl("list", "devices", "available", "-j"))["devices"].values():
        for device in devices:
            if device["name"] == name:
                return device["udid"]
    return simctl("create", name, kind).strip()


def end_group(process):
    """Ends a command of its own group and all that it started."""
    try:
        os.killpg(process.pid, signal.SIGTERM)
    # macOS says the second of a group that has ended.
    except (ProcessLookupError, PermissionError):
        pass


class Mac:
    """Does what the app's side asks for, because only the Mac can record the simulator."""

    def __init__(self, device):
        self.device = device
        self.recording = None
        self.film = None
        self.beside = []
        self.done = 0

    def record(self, part):
        self.stop()
        # A part before may have changed the size of the text and failed before it was set back.
        simctl("ui", self.device, "content_size", "large")
        (OUT / part).mkdir(exist_ok=True)
        self.film = OUT / part / "recording.mp4"
        self.recording = subprocess.Popen(
            ["xcrun", "simctl", "io", self.device, "recordVideo", "--codec", "h264", "--force", str(self.film)],
            stderr=subprocess.PIPE, text=True,
        )
        # It says "Recording started" with the first picture. If it never does, it has to end
        # by itself, or nobody would answer the app any more.
        too_long = threading.Timer(60, self.recording.kill)
        too_long.start()
        try:
            for line in self.recording.stderr:
                if "started" in line.lower():
                    return
        finally:
            too_long.cancel()
        raise RuntimeError("The recording didn't start.")

    def stop(self, _part=""):
        recording, self.recording = self.recording, None
        if not recording:
            return
        recording.send_signal(signal.SIGINT)
        try:
            recording.communicate(timeout=60)
        except subprocess.TimeoutExpired:
            recording.kill()
            raise RuntimeError("The recording didn't end, so it is broken.") from None
        if not self.film.exists() or not self.film.stat().st_size:
            raise RuntimeError("There is no recording.")

    def run(self, command):
        process = subprocess.Popen(
            command, shell=True, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True
        )
        try:
            said, _ = process.communicate(timeout=600)
        except subprocess.TimeoutExpired:
            end_group(process)
            raise RuntimeError(f"Took longer than 10 minutes: {command}") from None
        print(said, end="", flush=True)
        if process.returncode:
            raise RuntimeError(f"Ended with {process.returncode}: {command}")

    def start(self, command):
        # A group of its own, so that at the end all it started ends too.
        self.beside.append(subprocess.Popen(command, shell=True, cwd=ROOT, start_new_session=True))

    def answer(self):
        """Whether there was something to do."""
        ask = ASKS / f"{self.done + 1}.ask"
        if not ask.exists():
            return False
        self.done += 1
        wish, trouble = json.loads(ask.read_text()), ""
        try:
            {"record": self.record, "stop": self.stop, "run": self.run, "start": self.start}[wish["what"]](wish["rest"])
        except Exception as error:
            trouble = str(error) or type(error).__name__
        unfinished = ASKS / "unfinished"
        unfinished.write_text(trouble)
        unfinished.rename(ASKS / f"{self.done}.answer")
        return True

    def end(self):
        for process in self.beside:
            end_group(process)
        try:
            self.stop()
        except RuntimeError as error:
            print(error, file=sys.stderr)


def main():
    given = sys.argv[1:]
    check = "--check" in given
    given = [g for g in given if g != "--check"]
    if len(given) > 1 or (given and given[0] in ("-h", "--help")):
        sys.exit(__doc__)
    parts = read(given[0].strip() if given and given[0].strip() else "ios/tours/main.txt")
    if check:
        for part in parts:
            print(f"{part['name']}: {len(part['steps'])} steps, {' '.join(part['arguments']) or 'without the demo'}")
        return 0
    if not (ROOT / "ios/KuragariKit/KuragariRust.xcframework").exists():
        sys.exit("Run scripts/ios-rust.sh first.")

    shutil.rmtree(OUT, ignore_errors=True)
    ASKS.mkdir(parents=True)
    (ASKS / "steps.json").write_text(json.dumps(parts))
    device = simulator()
    simctl("bootstatus", device, "-b")
    simctl("status_bar", device, "override", "--time", "9:41", "--batteryState", "charged", "--batteryLevel", "100")
    # The keyboard otherwise explains itself first.
    simctl("spawn", device, "defaults", "write", "com.apple.keyboard.preferences", "DidShowContinuousPathIntroduction", "-bool", "true")

    mac = Mac(device)
    tests = subprocess.Popen(
        ["xcodebuild", "test", "-quiet", "-project", "ios/Kuragari.xcodeproj", "-scheme", "Tour",
         "-destination", f"platform=iOS Simulator,id={device}", "-resultBundlePath", str(OUT / "tour.xcresult"),
         "-parallel-testing-enabled", "NO"],
        cwd=ROOT,
        # xcodebuild hands on what starts with TEST_RUNNER_, without that.
        env={**os.environ, "TEST_RUNNER_TOUR": str(OUT)},
    )  # fmt: skip
    try:
        while tests.poll() is None:
            if not mac.answer():
                time.sleep(0.02)
    finally:
        if tests.poll() is None:
            tests.terminate()
        mac.end()
    shutil.rmtree(ASKS)
    log = OUT / "log.txt"
    print(log.read_text() if log.exists() else "The tour never began.")
    return tests.returncode or (0 if log.exists() else 1)


if __name__ == "__main__":
    sys.exit(main())
