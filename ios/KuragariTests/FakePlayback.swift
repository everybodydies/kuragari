import Foundation
import KuragariKit
import MPVUI
@testable import KuragariiOS
import SwiftUI
import Synchronization
import Testing
import UIKit

/// The server's side of one video: a real one of a minute, with picture
/// subtitles and then text subtitles in it.
nonisolated final class FakePlayback: Playback, @unchecked Sendable {
    struct Answers {
        var segments: [Segment] = []
        /// A part that moves, as far as one can jump over it.
        var moving: Segment?
        var following: [NextEpisode] = []
        var previous: NextEpisode?
        /// It plays from a download, with these downloaded after it.
        var downloaded: [NextEpisode]?
        /// Holds up what the server says of the episodes around it.
        var lookup: Gate?
        /// How often the server can't say what follows before it does.
        var silences = 0
        /// Which subtitles to show, by their place in the video.
        var subtitles: Int?
        /// Whether the video counts as whole where it ended.
        var isWhole = true
        /// The file is there at all.
        var isThere = true
        /// "Start a rewatch?"
        var offer: RewatchOffer?
        /// The audio tracks to ask the server for. The first one plays.
        var audio: [Track] = []
        /// The pictures for the timeline, a second each.
        var previews: Pictures?
    }

    private let answers: Answers
    private let places = Mutex<[Double]>([])
    private let silences: Mutex<Int>
    /// The audio tracks it was asked for with.
    let asked = Mutex<[Int32]>([])
    /// Holds up the server's answer to where it was closed.
    let stopping = Mutex<Gate?>(nil)
    /// Whether there is a next season to request, and how often it was asked for.
    let seasons = Mutex<(isKnown: Bool, asked: Int)>((true, 0))
    /// The parts whose question was closed.
    let closed = Mutex<[PartKind]>([])

    init(_ answers: Answers = Answers()) {
        self.answers = answers
        silences = Mutex(answers.silences)
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a made-up playback has no handle") }

    /// Where it was as it was closed, each time the server heard of that.
    var saved: [Double] { places.withLock { $0 } }

    override func source() -> PlayerSource {
        let file = Bundle(for: Self.self).url(forResource: "minute", withExtension: "mkv")
        return PlayerSource(
            itemId: "e1", url: answers.isThere ? file?.absoluteString ?? "" : "file:///nowhere.mkv",
            title: "Meridian", subtitle: "S1 · E1 · Low Water", safeSubtitle: "S1 · E1", imageUrl: nil, startAt: 0, duration: 60, subtitles: [], audioFiles: [], keptAudio: nil, audioTracks: answers.audio, convertedAudio: answers.audio.first?.index, subtitleTracks: []
        )
    }

    override func takesOver() {}
    override func leave(position: Double, duration: Double) async throws { _ = try await stop(position: position, duration: duration) }
    override func stop(position: Double, duration _: Double) async throws -> Bool {
        places.withLock { $0.append(position) }
        let gate = stopping.withLock { $0 }
        await gate?.wait()
        return true
    }

    override func subtitlePick(tracks: [PlayerTrack]) -> SubtitlePick {
        let inside = tracks.filter { !$0.audio }
        guard let at = answers.subtitles, inside.indices.contains(at) else { return .off }
        return .track(id: inside[at].id)
    }

    override func marks(chapters _: [Chapter], duration _: Double) async -> Marks { Marks(chapters: [], segments: answers.segments) }
    override func isDownload() -> Bool { answers.downloaded != nil }
    override func downloadedNeighbours() -> Neighbours { Neighbours(previous: nil, following: answers.downloaded) }
    override func neighbours() async -> Neighbours {
        await answers.lookup?.wait()
        let isSilent = silences.withLock { left in
            defer { left -= 1 }
            return left > 0
        }
        return Neighbours(previous: answers.previous, following: isSilent ? nil : answers.following)
    }

    override func fileInfo(picture: String?, length _: Double, audio: String?, subtitles: String?) -> [Fact] {
        [("Video", picture), ("Audio", audio), ("Subtitles", subtitles)].compactMap { label, value in
            value.map { Fact(label: label, value: $0, safeValue: $0, full: "") }
        }
    }

    override func isEnd(position _: Double, duration _: Double) -> Bool { answers.isWhole }
    override func rewatchOffer() async -> RewatchOffer? { answers.offer }
    override func options() -> [String: String] { [:] }
    override func audioPick(tracks _: [PlayerTrack]) -> Int64? { nil }
    override func keepTrack(tracks _: [PlayerTrack], audio _: Bool, picked _: Int64?) {}
    override func withAudio(index: Int32) async throws -> Playback {
        asked.withLock { $0.append(index) }
        var answers = self.answers
        answers.audio.sort { one, _ in one.index == index }
        return FakePlayback(answers)
    }

    override func canBeConverted() -> Bool { true }
    override func previewFrame(seconds: Double) -> PreviewFrame? { answers.previews?.frame(seconds) }
    override func previewImage(image: UInt32) async -> Data? { await answers.previews?.image(image) }
    override func report(position _: Double, duration _: Double, paused _: Bool, audio _: Int32?, subtitle _: Int32?) {}
    override func wentBack(position _: Double) {}
    override func parts() -> Parts? { nil }
    override func part(kind _: PartKind) -> PartPage {
        PartPage(
            title: "Intro", phrase: "the intro", name: "", place: .time, found: false, looking: false, edges: [], chapters: [],
            time: "", help: "", mode: nil, start: nil, end: nil, moves: false, length: 60
        )
    }

    override func partTimes(kind _: PartKind) -> String { "0:10 to 0:25" }
    override func closeQuestion(kind: PartKind) throws { closed.withLock { $0.append(kind) } }
    override func skippedParts() -> [Segment] {
        let closed = closed.withLock { $0 }
        return answers.segments.map { segment in
            var segment = segment
            if closed.contains(segment.kind) { segment.timed = false }
            return segment
        }
    }

    override func offerNextSeason() -> Bool {
        seasons.withLock { seasons in
            seasons.asked += 1
            return seasons.isKnown
        }
    }

    override func partAhead(position _: Double) -> String? { nil }
    override func songsOf() async -> SongsOf? { nil }
    override func heardSongs() async -> HeardSongs? { nil }
    override func jumpAhead(position _: Double) -> Segment? { answers.moving }
}

/// Pictures of a video, each an image of its own, that come when the test says.
nonisolated final class Pictures: Sendable {
    /// They are made on the iPhone, not the server's.
    private let madeHere: Bool
    /// Those that can't be had.
    private let lost: Set<UInt32>
    private let gates = Mutex<[UInt32: Gate]>([:])
    private let all = Mutex<[UInt32]>([])

    init(madeHere: Bool, lost: Set<UInt32> = []) {
        self.madeHere = madeHere
        self.lost = lost
    }

    /// Those asked for so far.
    var asked: [UInt32] { all.withLock { $0 } }

    func frame(_ seconds: Double) -> PreviewFrame {
        PreviewFrame(image: UInt32(seconds), x: 0, y: 0, width: 4, height: 2, madeHere: madeHere)
    }

    func image(_ number: UInt32) async -> Data? {
        let gate = gate(number)
        all.withLock { $0.append(number) }
        await gate.wait()
        guard !lost.contains(number) else { return nil }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: 4, height: 2), format: format).pngData { _ in }
    }

    func arrives(_ number: UInt32) { gate(number).open() }

    private func gate(_ number: UInt32) -> Gate {
        gates.withLock { gates in
            let gate = gates[number] ?? Gate()
            gates[number] = gate
            return gate
        }
    }
}

/// Shows a video, as mpv only opens it for a view, until the test is over.
struct Screen {
    private let window: UIWindow

    init(_ model: PlayerModel) throws {
        let scene = try #require(UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first)
        window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: MPVVideoPlayer(player: model.player))
        window.isHidden = false
    }

    func close() {
        window.isHidden = true
        window.rootViewController = nil
    }
}
