import KuragariKit
import SwiftUI

/// The server that is signed in to, and how far its certificate is trusted.
struct JellyfinView: View {
    let account: Account

    /// Without what nearly every address begins with.
    private var address: String {
        account.serverUrl.hasPrefix("https://") ? String(account.serverUrl.dropFirst(8)) : account.serverUrl
    }

    var body: some View {
        List {
            Section {
                if !account.serverName.isEmpty { FactRow("Server", value: account.serverName) }
                FactRow("Address", value: address)
            }
            TrustSection(seerr: false, server: account.serverName.isEmpty ? "your server" : account.serverName)
        }
        .settingsList()
        .navigationTitle("Jellyfin")
        .navigationBarTitleDisplayMode(.inline)
    }
}
