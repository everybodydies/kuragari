import SwiftUI

/// A row of a page that the user can hide or move.
struct RowChoice: Identifiable {
    let id: String
    let title: String
    /// Whose it is, or "".
    let note: String
    var shown = true
}

/// Which rows a page has, and in what order.
struct RowChoices<Lead: View>: View {
    /// "Rows", or whose they are where a page has two of these.
    let title: String
    let rows: [RowChoice]
    /// Not as they come.
    let custom: Bool
    /// `nil` where all of them always show, and only their order is picked.
    let show: ((String, Bool) -> Void)?
    /// Puts one where another is.
    let move: (String, String) -> Void
    let reset: () -> Void
    /// Above the rows, for what changes which there are.
    @ViewBuilder let lead: Lead

    @State private var resets = false

    private var resetName: String { show == nil ? "Reset Order" : "Reset \(title)" }

    var body: some View {
        Section {
            lead
            ForEach(rows) { row in
                line(row).accessibilityActions {
                    if row.id != rows.first?.id { Button("Move Up") { move(row, by: -1) } }
                    if row.id != rows.last?.id { Button("Move Down") { move(row, by: 1) } }
                }
            }
            .onMove { from, to in
                guard let from = from.first, rows.indices.contains(from) else { return }
                // `to` counts the row that is on its way.
                move(rows[from], by: (to > from ? to - 1 : to) - from)
            }
        } header: {
            Text(title)
        } footer: {
            Text("Hold and drag to change the order. A \(show == nil ? "section" : "row") with nothing in it doesn't show.")
        }
        if custom {
            Section {
                Button(resetName) { resets = true }
                    .confirmationDialog(show == nil ? "Put them back in the usual order?" : "Show every row, in the usual order?", isPresented: $resets, titleVisibility: .visible) {
                        Button(resetName, action: reset)
                    }
            }
        }
    }

    @ViewBuilder private func line(_ row: RowChoice) -> some View {
        if let show {
            Toggle(isOn: Binding { row.shown } set: { show(row.id, $0) }) {
                Text(row.title).foregroundStyle(row.shown ? Theme.text : Theme.secondary)
                if !row.note.isEmpty { Text(row.note) }
            }
            .tint(Theme.brand)
        } else {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.title).foregroundStyle(Theme.text)
                    if !row.note.isEmpty { Text(row.note).font(.subheadline).foregroundStyle(Theme.secondary) }
                }
                Spacer(minLength: 8)
                // Nothing else says that it can be dragged.
                Image(systemName: "line.3.horizontal").foregroundStyle(Theme.tertiary).accessibilityHidden(true)
            }
            .accessibilityElement(children: .combine)
        }
    }

    private func move(_ row: RowChoice, by steps: Int) {
        guard let at = rows.firstIndex(where: { $0.id == row.id }), steps != 0, rows.indices.contains(at + steps) else { return }
        move(row.id, rows[at + steps].id)
    }
}

extension RowChoices where Lead == EmptyView {
    init(title: String, rows: [RowChoice], custom: Bool, show: ((String, Bool) -> Void)?, move: @escaping (String, String) -> Void, reset: @escaping () -> Void) {
        self.init(title: title, rows: rows, custom: custom, show: show, move: move, reset: reset) { EmptyView() }
    }
}
