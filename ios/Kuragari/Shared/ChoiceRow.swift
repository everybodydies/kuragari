import SwiftUI

/// "Custom…" at the end of a choice, which asks for a number.
struct CustomNumber<Value: Hashable> {
    var title = "Custom…"
    let range: ClosedRange<UInt32>
    /// "seconds"
    var unit = ""
    /// The choice for a number.
    let value: (UInt32) -> Value

    /// What stands for this in the menu: no number is that high.
    fileprivate var tag: Value { value(.max) }
    fileprivate var limits: String {
        "From \(range.lowerBound.formatted(.number.locale(.words))) to \(range.upperBound.formatted(.number.locale(.words)))\(unit.isEmpty ? "" : " \(unit)")."
    }
}

/// A row of a settings list that opens a menu to pick one of several. The
/// system's own cuts off its words in the largest text sizes, so there the
/// value gets the lines it needs, under the name.
struct ChoiceRow<Value: Hashable, Options: View>: View {
    let name: String
    /// The words for what is picked.
    let value: String
    @Binding var picked: Value
    var custom: [CustomNumber<Value>] = []
    @ViewBuilder let options: Options

    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.isEnabled) private var isEnabled
    /// Which of `custom` asks for its number.
    @State private var asked: Int?
    @State private var text = ""
    /// The number that was typed before and can't be.
    @State private var wrong = ""

    private func set(_ at: Int) {
        guard !text.isEmpty else { return }
        let number = number(for: at)
        if number == nil { (wrong, text) = (text, "") }
        Task {
            // Not before this alert is gone: a choice may ask something, too.
            try? await Task.sleep(for: .milliseconds(350))
            if let number { picked = custom[at].value(number) } else { asked = at }
        }
    }

    private func number(for at: Int) -> UInt32? {
        // A keyboard may have the digits of another script.
        let digits = text.compactMap { $0.wholeNumberValue.map(String.init) }
        guard digits.count == text.count, let number = UInt32(digits.joined()) else { return nil }
        return custom[at].range.contains(number) ? number : nil
    }

    /// Picking "Custom…" asks, and until the answer nothing changes.
    private var selection: Binding<Value> {
        Binding { picked } set: { new in
            guard let at = custom.firstIndex(where: { $0.tag == new }) else { return picked = new }
            (text, wrong) = ("", "")
            asked = at
        }
    }

    @ViewBuilder private var all: some View {
        options
        if !custom.isEmpty {
            Section { ForEach(custom.indices, id: \.self) { Text(custom[$0].title).tag(custom[$0].tag) } }
        }
    }

    var body: some View {
        row.alert(name, isPresented: Binding { asked != nil } set: { if !$0 { asked = nil } }, presenting: asked) { at in
            TextField("Number", text: $text).keyboardType(.numberPad)
            Button("Cancel", role: .cancel) {}
            // Always there to tap: an alert doesn't show that a button is off.
            Button("Set") { set(at) }
        } message: { at in
            Text(wrong.isEmpty ? custom[at].limits : "\(wrong) isn't possible. \(custom[at].limits)")
        }
        // For the search in Settings.
        .id(name)
    }

    @ViewBuilder private var row: some View {
        if textSize.isAccessibilitySize {
            Menu {
                Picker(name, selection: selection) { all }
                    .pickerStyle(.inline)
                    .labelsHidden()
            } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(name).foregroundStyle(Theme.text)
                    Text(value).foregroundStyle(isEnabled ? Theme.accent : Theme.secondary)
                }
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 6)
                .contentShape(.rect)
            }
            .accessibilityLabel(name)
            .accessibilityValue(value)
        } else {
            Picker(name, selection: selection) { all }
                // It keeps the colour it was made with.
                .id(Theme.accent)
        }
    }
}

extension [UInt32] {
    /// With `picked`, which a settings file may have from outside the list.
    func with(_ picked: UInt32) -> [UInt32] { contains(picked) ? self : (self + [picked]).sorted() }
}

/// A `ChoiceRow` for a plain list of values with their words. One that isn't
/// on it, from a settings file, shows as it is.
struct ListedChoice<Value: Hashable>: View {
    let name: String
    let all: [(value: Value, name: String)]
    /// "seconds", for a value that isn't in `all`.
    var unit = ""
    @Binding var picked: Value
    var custom: CustomNumber<Value>?

    private var choices: [(value: Value, name: String)] {
        all.contains { $0.value == picked } ? all : all + [(picked, unit.isEmpty ? "\(picked)" : "\(picked) \(unit)")]
    }

    var body: some View {
        let choices = choices
        ChoiceRow(name: name, value: choices.first { $0.value == picked }?.name ?? "", picked: $picked, custom: custom.map { [$0] } ?? []) {
            ForEach(choices, id: \.value) { Text($0.name).tag($0.value) }
        }
    }
}

extension ListedChoice where Value == UInt32 {
    /// One that takes other numbers in `range` too.
    init(name: String, all: [(value: UInt32, name: String)], unit: String, picked: Binding<UInt32>, range: ClosedRange<UInt32>) {
        self.init(name: name, all: all, unit: unit, picked: picked, custom: CustomNumber(range: range, unit: unit) { $0 })
    }
}
