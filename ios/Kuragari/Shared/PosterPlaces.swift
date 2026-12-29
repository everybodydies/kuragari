import SwiftUI

/// Which posters of a grid glide when other filters are on: those whose
/// new place is right beside, over or under the old one, also at an angle. All
/// others would cross the screen, so they fade, by being another view from then on. Not watched by
/// the grid, which asks as it is drawn.
final class PosterPlaces {
    private var ids: [String] = []
    private var filters = ""
    /// How often each was made anew.
    private var turns: [String: Int] = [:]

    /// What the grid knows a poster by, for a jump to it.
    func id(of poster: String) -> String { turns[poster].map { "\(poster) \($0)" } ?? poster }

    /// Takes over what the grid shows now. Asked again for the same, nothing
    /// changes. `stays`: none may glide, as with Reduce Motion.
    func settle(_ new: [String], filters: String, columns: Int, stays: Bool) {
        defer { (ids, self.filters) = (new, filters) }
        guard filters != self.filters, !ids.isEmpty else { return }
        let before = Dictionary(ids.enumerated().map { ($1, $0) }) { first, _ in first }
        for (now, id) in new.enumerated() {
            guard let was = before[id], was != now else { continue }
            let isNear = abs(was / columns - now / columns) <= 1 && abs(was % columns - now % columns) <= 1
            if stays || !isNear { turns[id, default: 0] += 1 }
        }
    }

    /// What a grid under another one is known by, with its heading. When other
    /// filters leave another number of posters above it, it fades as a whole:
    /// those that leave it would ride along. A deleted one only moves it up.
    /// Each such grid asks one of its own.
    func section(_ name: String, after above: Int, filters: String) -> String {
        settle((0 ..< above).map(String.init) + [name], filters: filters, columns: 1, stays: true)
        return id(of: name)
    }
}
