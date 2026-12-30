import KuragariKit
import SwiftUI

/// Where a title stands on the user's lists, as one of the buttons under Play:
/// filled when it is on one. The status and the score are behind it.
struct StandingButton: View {
    /// None yet, or none that knows the title.
    let standings: [Standing]
    /// Opens Fix Match, for a title that neither service knows, or that was
    /// set to "Don't track" there.
    var fix: (() -> Void)?
    /// The menu says each service by name, as `StandingMenu` has it. The row of
    /// buttons stops growing before that, so the page has to tell.
    var names = false
    /// Opens an entry in the list editor.
    let edit: (String) -> Void
    let open: (WebPage) -> Void

    private var isOn: Bool { standings.contains { $0.state != "none" } }

    var body: some View {
        Group {
            if !standings.contains(where: \.leads) {
                Button { fix?() } label: { symbol }
                    .disabled(fix == nil)
                    .accessibilityHint("Picks the title on your services for this one")
            } else if standings.count > 1 {
                StandingMenu(standings: standings, names: names, lead: lead) { symbol }
            } else if let one = standings.first {
                Button { lead(one) } label: { symbol }
            }
        }
        .accessibilityValue(standings.isEmpty ? fix == nil ? "" : "Not matched" : standings.map(\.spoken).joined(separator: ". "))
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    private var symbol: some View { ToolSymbol(name: "Your List", symbol: isOn ? "bookmark.fill" : "bookmark", on: isOn) }

    private func lead(_ one: Standing) { one.lead(edit: edit, open: open) }
}

/// Both services, each with where the title stands there.
private struct StandingMenu<Face: View>: View {
    let standings: [Standing]
    var names = false
    let lead: (Standing) -> Void
    @ViewBuilder let face: Face

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        Menu {
            ForEach(standings, id: \.service) { one in
                Button { lead(one) } label: {
                    // In two lines: in one it is too long, and breaks before a dot.
                    // In the largest text sizes iOS leaves the icons out.
                    Text(names || textSize.isAccessibilitySize ? "\(one.service) · \(one.status)" : one.status)
                    if !one.more.isEmpty { Text(one.more) }
                    // Its icon names the service, as behind the averages.
                    Image(one.service)
                }
                .disabled(!one.leads)
                .accessibilityLabel(one.spoken)
            }
        } label: {
            face
        }
        .menuOrder(.fixed)
    }
}

private extension Standing {
    /// A tap has somewhere to go.
    var leads: Bool { !entry.isEmpty || WebPage(url) != nil }

    /// To its entry in the list editor, or its page on the web.
    func lead(edit: (String) -> Void, open: (WebPage) -> Void) {
        if entry.isEmpty { WebPage(url).map(open) } else { edit(entry) }
    }

    /// "Season 2 · 5 of 12 · ★ 8", what goes with `status`. That Simkl has a
    /// whole show goes without saying. A line ends only
    /// after a dot.
    var more: String {
        let about = scope.isEmpty || scope == "Whole series" ? [] : [scope]
        return (about + stands.components(separatedBy: " · ").dropFirst() + (score.isEmpty ? [] : ["★ \(score)"])).map { $0.replacing(" ", with: "\u{A0}") }.joined(separator: "\u{A0}· ")
    }

    var spoken: String { "\(service), \(label)\(score.isEmpty ? "" : ", your score \(score)")" }

    /// "Watching · 14 of 36", without what it is about: the menu tells.
    var stands: String {
        let about = "\(scope.isEmpty ? "Whole series" : scope) · "
        return (label.hasPrefix(about) ? String(label.dropFirst(about.count)) : label).titleCased
    }

    /// "Watching"
    var status: String { stands.components(separatedBy: " · ").first ?? stands }
}
