import Foundation

extension Locale {
    /// How the app writes days and numbers in its own words, which are English
    /// in any region: "3 Oct 2026", "1.5×". Not for times, where iOS knows
    /// whether someone reads 24 hours.
    static let words = Locale(identifier: "en_GB")
}

extension String {
    /// As iOS writes buttons and headings: "This season" becomes "This Season".
    /// For words that both apps share, as the desktop writes them small.
    var titleCased: String {
        let words = split(separator: " ", omittingEmptySubsequences: false)
        return words.enumerated().map { at, word in
            if at > 0, at < words.count - 1, Self.small.contains(String(word)) { return String(word) }
            // "iPhone" stays.
            if word.dropFirst().contains(where: \.isUppercase) { return String(word) }
            return word.prefix(1).uppercased() + word.dropFirst()
        }
        .joined(separator: " ")
    }

    /// A file name or an address is one long word to the system, which breaks it
    /// with hyphens that aren't in it. This lets a line end after its signs.
    /// Only to look at: the places for that are in the text.
    var breakable: String {
        replacing(#/[._:\/](?=\p{L})|[:\/](?=\d)/#) { "\($0.output)\u{200B}" }
    }

    private static let small: Set<String> = ["a", "an", "the", "and", "or", "of", "in", "on", "for", "to", "with", "at", "as", "per", "from", "by", "up"]
}
