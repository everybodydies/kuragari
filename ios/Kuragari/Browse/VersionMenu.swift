import KuragariKit
import SwiftUI

/// Which file of a title plays and downloads, where the server has several.
struct VersionMenu: View {
    let versions: Versions
    let pick: (Version, Versions) -> Void

    private var chosen: Version? {
        let at = Int(versions.chosen)
        return versions.files.indices.contains(at) ? versions.files[at] : nil
    }

    var body: some View {
        Menu {
            Section(versions.note) {
                ForEach(versions.files, id: \.id) { version in
                    Toggle(isOn: Binding(get: { version == chosen }, set: { on in if on { pick(version, versions) } })) {
                        Text(version.name)
                        if !version.detail.isEmpty { Text(version.detail) }
                    }
                }
            }
        } label: {
            MenuLine(text: versions.episode.isEmpty ? chosen?.name ?? "" : "\(versions.episode): \(chosen?.name ?? "")")
        }
        .buttonStyle(CardButtonStyle())
        // The largest first, also when it opens upwards.
        .menuOrder(.fixed)
        .accessibilityLabel("Version")
        .accessibilityValue(chosen.map { "\($0.name), \($0.detail)" } ?? "")
    }
}
