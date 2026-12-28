import KuragariKit
import SwiftUI

/// Where a title stands on the user's lists, as one quiet line. With one
/// service it opens the entry there, with both a menu of the two.
struct StandingLine: View {
    let standings: [Standing]
    /// Opens Fix Match, for a title that neither service knows.
    var fix: (() -> Void)?
    /// Opens an entry in the list editor.
    let edit: (String) -> Void
    let open: (WebPage) -> Void

    /// How far a tap may miss the line, above and under it.
    static let reach = 10.0

    @ScaledMetric(relativeTo: .subheadline) private var icon = 14.0

    /// Those that have it on a list.
    private var listed: [Standing] { standings.filter { $0.state != "none" } }

    var body: some View {
        Group {
            if standings.isEmpty, let fix {
                Button(action: fix) { line("Not Matched", symbol: "questionmark.circle", tells: "Fix Match") }
                    .accessibilityHint("Picks the title on your services for this one")
            } else if standings.count > 1 {
                StandingMenu(standings: standings, lead: lead) { summary }
            } else if let one = standings.first {
                Button { lead(one) } label: { summary }
                    .disabled(!one.leads)
                    .accessibilityHint(one.entry.isEmpty ? "" : "Opens it in the list editor")
            }
        }
        .buttonStyle(.plain)
        // The finger gets more than the line looks to take.
        .padding(.vertical, -Self.reach)
    }

    private func lead(_ one: Standing) { one.lead(edit: edit, open: open) }

    @ViewBuilder private var summary: some View {
        let states = Set(listed.map(\.state))
        if states.count > 1 {
            // They don't agree: which says what.
            line {
                // One under the other rather than broken in the middle.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 14) { ForEach(listed, id: \.service) { on($0, $0.status).fixedSize() } }
                    VStack(alignment: .leading, spacing: 4) { ForEach(listed, id: \.service) { on($0, $0.status) } }
                }
            }
        } else if let first = listed.first {
            // Where it's missing on the other one, or has no menu to tell what
            // it is about, the line does.
            let lacks = standings.contains { $0.state == "none" && !$0.entry.isEmpty }
            let score = listed.first { !$0.score.isEmpty }?.score ?? ""
            if standings.count > 1, lacks {
                line(score: score) { on(first, first.stands) }
            } else {
                line(standings.count == 1 ? first.label.titleCased : first.stands, symbol: first.symbol, isOn: first.state == "watching" || first.state == "completed", score: score)
            }
        } else if let first = standings.first(where: { !$0.entry.isEmpty }), first.label == "Not on your list" {
            line("Add to Your List", symbol: first.symbol)
        } else if let first = standings.first {
            // "Not tracked", as picked in Fix Match.
            line(first.label.titleCased, symbol: "minus.circle")
        }
    }

    /// The service's icon, which both are named after, and how the title stands there.
    private func on(_ one: Standing, _ words: String) -> some View {
        HStack(spacing: 6) {
            Image(one.service).resizable().scaledToFit().frame(width: icon, height: icon).foregroundStyle(Theme.secondary)
            Text(words).foregroundStyle(Theme.text)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(words) on \(one.service)")
    }

    private func line(_ words: String, symbol: String, isOn: Bool = false, score: String = "", tells: String = "") -> some View {
        line(score: score) {
            Image(systemName: symbol).foregroundStyle(isOn ? Theme.accent : Theme.secondary)
            Text(words).foregroundStyle(Theme.text)
            if !tells.isEmpty { Text(tells).foregroundStyle(Theme.accent) }
        }
    }

    private func line(score: String = "", @ViewBuilder says: () -> some View) -> some View {
        HStack(spacing: 6) {
            says()
            if !score.isEmpty {
                HStack(spacing: 2) {
                    Image(systemName: "star.fill").imageScale(.small)
                    Text(score).monospacedDigit()
                }
                .foregroundStyle(Theme.accent)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Your score \(score)")
            }
            if standings.contains(where: \.leads) {
                Image(systemName: standings.count > 1 ? "chevron.down" : "chevron.right")
                    .imageScale(.small)
                    .foregroundStyle(Theme.secondary)
                    .accessibilityHidden(true)
            }
        }
        .font(.subheadline.weight(.medium))
        .multilineTextAlignment(.center)
        .frame(minHeight: 44)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        // Larger, it breaks after every word. The menu and the editor grow on.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
}

/// Where a title stands on the user's lists, as one of the buttons under Play:
/// filled when it is on one. What the line says is behind it.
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
        let about = scope.isEmpty || scope == "Whole show" ? [] : [scope]
        return (about + stands.components(separatedBy: " · ").dropFirst() + (score.isEmpty ? [] : ["★ \(score)"])).map { $0.replacing(" ", with: "\u{A0}") }.joined(separator: "\u{A0}· ")
    }

    var spoken: String { "\(service), \(label)\(score.isEmpty ? "" : ", your score \(score)")" }

    /// "Watching · 14 of 36", without what it is about: the menu tells.
    var stands: String {
        let about = "\(scope.isEmpty ? "Whole show" : scope) · "
        return (label.hasPrefix(about) ? String(label.dropFirst(about.count)) : label).titleCased
    }

    /// "Watching"
    var status: String { stands.components(separatedBy: " · ").first ?? stands }

    var symbol: String {
        switch state {
        case "watching": "play.circle.fill"
        case "completed": "checkmark.circle.fill"
        case "planned": "bookmark.fill"
        case "paused": "pause.circle.fill"
        case "dropped": "xmark.circle.fill"
        default: "plus.circle"
        }
    }
}
