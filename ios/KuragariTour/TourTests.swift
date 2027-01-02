import XCTest

/// Goes through the steps that `scripts/ios-tour.py` hands over. What each step does is
/// explained there. An XCUITest beside this file runs in the same go and can use `Mac` too.
final class TourTests: XCTestCase {
    /// A tap or typing that doesn't work throws nothing, XCTest only writes it down.
    private var trouble: String?

    override func record(_ issue: XCTIssue) {
        // iOS also warns about the app, as of a slow call when a video plays.
        if issue.severity != .warning { trouble = trouble ?? issue.compactDescription }
        super.record(issue)
    }

    @MainActor
    func testTour() throws {
        let mac = try Mac()
        for part in try mac.parts() {
            let walk = Walk(part: part, mac: mac)
            trouble = nil
            func check() throws { if let trouble { throw Trouble(trouble) } }
            do {
                try mac.ask("record", part.name)
                walk.began = .now
                walk.open()
                try check()
                for step in part.steps {
                    try walk.take(step)
                    try check()
                }
                mac.log("   ok: \(part.name)")
            } catch {
                walk.leaveTrace()
                mac.log("   FAILED: \(part.name): \(error)")
                XCTFail("\(part.name): \(error)")
            }
            // A moment to see how the last step ends.
            Thread.sleep(forTimeInterval: 0.5)
            do { try mac.ask("stop", part.name) } catch {
                mac.log("   NO RECORDING: \(part.name): \(error)")
                XCTFail("\(part.name): \(error)")
            }
        }
    }
}

struct Trouble: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

struct Part: Decodable {
    /// Also its folder's name.
    let name: String
    let arguments: [String]
    let steps: [Step]
}

struct Step: Decodable {
    let what: String
    let rest: String
}

/// The script on the Mac. Both see one folder: the simulator has no walls to the Mac's disk.
@MainActor
final class Mac {
    let folder: URL
    private var asked = 0

    init() throws {
        guard let path = ProcessInfo.processInfo.environment["TOUR"] else {
            throw XCTSkip("Only scripts/ios-tour.py starts this.")
        }
        folder = URL(filePath: path)
    }

    func parts() throws -> [Part] {
        try JSONDecoder().decode([Part].self, from: Data(contentsOf: folder.appending(path: "asks/steps.json")))
    }

    /// `record` and `stop` with a part's name, or `run` and `start` with a command.
    func ask(_ what: String, _ rest: String) throws {
        asked += 1
        let answer = folder.appending(path: "asks/\(asked).answer")
        try JSONEncoder().encode(["what": what, "rest": rest])
            .write(to: folder.appending(path: "asks/\(asked).ask"), options: .atomic)
        let end = Date.now.addingTimeInterval(660)
        while Date.now < end {
            if let words = try? String(contentsOf: answer, encoding: .utf8) {
                if !words.isEmpty { throw Trouble(words) }
                return
            }
            Thread.sleep(forTimeInterval: 0.05)
        }
        throw Trouble("The script didn't answer to: \(what) \(rest)")
    }

    func picture(_ name: String, in part: String) throws {
        let to = folder.appending(path: part)
        try FileManager.default.createDirectory(at: to, withIntermediateDirectories: true)
        try XCUIScreen.main.screenshot().pngRepresentation.write(to: to.appending(path: "\(name).png"))
    }

    func log(_ line: String) {
        let file = folder.appending(path: "log.txt")
        if !FileManager.default.fileExists(atPath: file.path) { try? Data().write(to: file) }
        guard let handle = try? FileHandle(forWritingTo: file) else { return }
        _ = try? handle.seekToEnd()
        try? handle.write(contentsOf: Data((line + "\n").utf8))
        try? handle.close()
    }
}

@MainActor
private final class Walk {
    private let part: Part
    private let mac: Mac
    private let app = XCUIApplication()
    private let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    /// When the recording began, to find a step in it.
    var began = Date.now

    init(part: Part, mac: Mac) {
        self.part = part
        self.mac = mac
    }

    func open() {
        // The part before may have stopped halfway.
        XCUIDevice.shared.orientation = .portrait
        app.launchArguments = part.arguments
        app.launch()
    }

    func take(_ step: Step) throws {
        mac.log(String(format: "%7.2f  ", Date.now.timeIntervalSince(began)) + "\(step.what) \(step.rest)")
        switch step.what {
        case "tap":
            try place(step.rest).tap()
        case "hold":
            let (text, seconds) = split(step.rest, at: " for ", usual: 1)
            try place(text).press(forDuration: seconds)
        case "swipe":
            try swipe(step.rest)
        case "drag":
            let (points, seconds) = split(step.rest, at: " for ", usual: 0)
            let ends = points.split(separator: " ").compactMap { point(String($0)) }
            guard ends.count == 2 else { throw Trouble("Not two places: \(points)") }
            at(ends[0]).press(forDuration: 0.05, thenDragTo: at(ends[1]), withVelocity: .slow, thenHoldForDuration: seconds)
        case "back":
            at(CGPoint(x: 0.005, y: 0.5)).press(forDuration: 0.05, thenDragTo: at(CGPoint(x: 0.9, y: 0.5)), withVelocity: .default, thenHoldForDuration: 0)
        case "type":
            app.typeText(step.rest)
        case "see":
            _ = try find(step.rest)
        case "gone":
            _ = try wait("Still there: \(step.rest)") {
                let (words, number) = self.numbered(step.rest)
                return try self.nodes(words).count < number ? true : nil
            }
        case "wait":
            Thread.sleep(forTimeInterval: Double(step.rest) ?? 1)
        case "shot":
            try mac.picture(step.rest, in: part.name)
        case "texts":
            try write(texts(), to: "\(step.rest).txt")
        case "turn":
            XCUIDevice.shared.orientation = step.rest == "upright" ? .portrait : .landscapeLeft
        case "leave":
            XCUIDevice.shared.press(.home)
        case "return":
            app.activate()
        case "restart":
            app.terminate()
            app.launch()
        case "run", "start":
            try mac.ask(step.what, step.rest)
        default:
            throw Trouble("No such step: \(step.what)")
        }
    }

    /// What was there when a step failed, so the next try needs no guessing.
    func leaveTrace() {
        try? mac.picture("failed", in: part.name)
        try? write(texts(), to: "failed.txt")
    }

    private func write(_ text: String, to name: String) throws {
        let folder = mac.folder.appending(path: part.name)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try text.write(to: folder.appending(path: name), atomically: true, encoding: .utf8)
    }

    // MARK: Places

    private func split(_ text: String, at word: String, usual: Double) -> (String, Double) {
        guard let at = text.range(of: word, options: .backwards), let number = Double(text[at.upperBound...]) else { return (text, usual) }
        return (String(text[..<at.lowerBound]), number)
    }

    /// `0.5,0.3`: parts of the screen's width and height.
    private func point(_ text: String) -> CGPoint? {
        let numbers = text.split(separator: ",").map { Double($0) }
        guard numbers.count == 2, let x = numbers[0], let y = numbers[1] else { return nil }
        return CGPoint(x: x, y: y)
    }

    private func at(_ point: CGPoint) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: CGVector(dx: point.x, dy: point.y))
    }

    private func place(_ text: String) throws -> XCUICoordinate {
        if let point = point(text) { return at(point) }
        let frame = try find(text).frame
        // Through the window and not the element, which may be gone by now.
        return app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY))
    }

    private func swipe(_ text: String) throws {
        let (way, where_) = text.range(of: " on ").map { (String(text[..<$0.lowerBound]), String(text[$0.upperBound...])) } ?? (text, "")
        var area = CGRect(x: 0.5, y: 0.5, width: 0, height: 0)
        let screen = app.frame
        if let point = point(where_) {
            area.origin = point
        } else if !where_.isEmpty {
            let frame = try find(where_).frame
            area.origin = CGPoint(x: frame.midX / screen.width, y: frame.midY / screen.height)
        }
        let words = way.split(separator: " ").map(String.init)
        let (x, y): (Double, Double) = switch words.first {
        case "up": (0, -0.2)
        case "down": (0, 0.2)
        case "left": (-0.3, 0)
        default: (0.3, 0)
        }
        // Beginning at the very edge would go back, leave the app or open what iOS has there.
        let from = CGPoint(x: min(max(area.minX - x, 0.1), 0.9), y: min(max(area.minY - y, 0.12), 0.88))
        let to = CGPoint(x: min(max(area.minX + x, 0.03), 0.97), y: min(max(area.minY + y, 0.06), 0.94))
        at(from).press(
            forDuration: 0.02, thenDragTo: at(to),
            withVelocity: words.contains("slowly") ? .slow : words.contains("fast") ? .fast : .default, thenHoldForDuration: 0
        )
    }

    // MARK: Finding

    private func wait<T>(_ trouble: String, for look: () throws -> T?) throws -> T {
        let end = Date.now.addingTimeInterval(10)
        repeat {
            if let found = try look() { return found }
            Thread.sleep(forTimeInterval: 0.2)
        } while Date.now < end
        throw Trouble(trouble)
    }

    /// `Season 2 #3` is the third one with that text.
    private func numbered(_ text: String) -> (words: String, number: Int) {
        guard let at = text.range(of: " #", options: .backwards), let number = Int(text[at.upperBound...]) else { return (text, 1) }
        return (String(text[..<at.lowerBound]), number)
    }

    private func find(_ text: String) throws -> XCUIElementSnapshot {
        let (words, number) = numbered(text)
        return try wait("Not on the screen: \(text)") {
            let all = try self.nodes(words)
            return all.indices.contains(number - 1) ? all[number - 1] : nil
        }
    }

    /// In one look at the whole screen: asking element by element fails when one goes away
    /// meanwhile. The closest kind of match wins, and what can be tapped comes first.
    private func nodes(_ text: String) throws -> [XCUIElementSnapshot] {
        // Questions of iOS itself, such as the one about notifications, lie on top.
        let alerts = system.alerts.firstMatch.exists ? [try system.alerts.firstMatch.snapshot()] : []
        let root = try app.snapshot()
        let keyboard = frame(ofKeyboardIn: root)
        let ways: [(String) -> Bool] = [
            { $0.compare(text, options: .caseInsensitive) == .orderedSame },
            { $0.range(of: text, options: [.caseInsensitive, .anchored]) != nil },
            { $0.range(of: text, options: .caseInsensitive) != nil },
        ]
        for fits in ways {
            var found: [XCUIElementSnapshot] = []
            for top in alerts + [root] { collect(top, screen: root.frame, keyboard: keyboard, fits, into: &found) }
            if !found.isEmpty { return found.filter(canBeTapped) + found.filter { !canBeTapped($0) } }
        }
        return []
    }

    private func frame(ofKeyboardIn node: XCUIElementSnapshot) -> CGRect {
        if node.elementType == .keyboard { return node.frame }
        for child in node.children {
            let frame = frame(ofKeyboardIn: child)
            if !frame.isNull { return frame }
        }
        return .null
    }

    /// What the keyboard covers isn't on the screen: a tap there would type a letter.
    private func collect(_ node: XCUIElementSnapshot, screen: CGRect, keyboard: CGRect, _ fits: (String) -> Bool, into found: inout [XCUIElementSnapshot]) {
        let middle = CGPoint(x: node.frame.midX, y: node.frame.midY)
        // The app and its window are called Kuragari.
        let named = node.elementType != .application && node.elementType != .window
        let keyboard = node.elementType == .keyboard ? .null : keyboard
        if named, screen.contains(middle), !keyboard.contains(middle), words(of: node).contains(where: fits) {
            // What is in it mostly has the same name.
            found.append(node)
            return
        }
        for child in node.children { collect(child, screen: screen, keyboard: keyboard, fits, into: &found) }
    }

    private func words(of node: XCUIElementSnapshot) -> [String] {
        [node.label, node.identifier, node.value as? String ?? "", node.placeholderValue ?? ""].filter { !$0.isEmpty }
    }

    private func canBeTapped(_ node: XCUIElementSnapshot) -> Bool {
        [.button, .link, .textField, .secureTextField, .searchField, .switch, .menuItem, .segmentedControl, .tab].contains(node.elementType)
    }

    /// Each element with a name, and where it is.
    private func texts() throws -> String {
        var lines: [String] = []
        func add(_ node: XCUIElementSnapshot) {
            let words = words(of: node)
            if !words.isEmpty {
                let f = node.frame
                // What isn't laid out is infinitely far away.
                let place = [f.minX, f.minY, f.width, f.height].allSatisfy(\.isFinite) ? "\(Int(f.minX)),\(Int(f.minY)) \(Int(f.width))x\(Int(f.height))" : "nowhere"
                lines.append("\(place)\(canBeTapped(node) ? " [can be tapped]" : "")  \(words.joined(separator: " | "))")
            }
            node.children.forEach(add)
        }
        if system.alerts.firstMatch.exists { add(try system.alerts.firstMatch.snapshot()) }
        add(try app.snapshot())
        return lines.joined(separator: "\n") + "\n"
    }
}
