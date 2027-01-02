#if DEBUG
import Foundation
import KuragariKit

/// Signing in, and the settings that aren't about one area.
nonisolated class DemoAccount: DemoBase, @unchecked Sendable {
    override func restore() async throws -> Account? { Self.account }

    /// The password "wrong" is wrong.
    override func signIn(address: String, username: String, password: String) async throws -> SignedIn {
        try? await Task.sleep(for: .seconds(1))
        guard password != "wrong" else { throw KuragariError.SignIn(message: "Wrong username or password.", field: .password) }
        return SignedIn(account: Self.account, notRemembered: nil)
    }

    override func quickConnect(address: String, listener: any QuickConnectListener) async throws -> SignedIn {
        try? await Task.sleep(for: .seconds(1))
        listener.code(code: "482913", seconds: 300)
        try await Task.sleep(for: .seconds(20))
        listener.approved()
        try? await Task.sleep(for: .seconds(1))
        return SignedIn(account: Self.account, notRemembered: nil)
    }

    private var isTrusted = true

    override func watchTrust(listener: any TrustListener) {
        guard ProcessInfo.processInfo.arguments.contains("-demo-changed") else { return }
        isTrusted = false
        listener.changed(question: trustQuestion(seerr: false))
    }

    override func serverTrust(seerr: Bool) -> ServerTrust {
        ServerTrust(since: kind == .empty ? "" : "1 January 2027", fingerprint: Self.print, isRefused: !isTrusted)
    }

    override func trustQuestion(seerr: Bool) -> TrustQuestion? {
        guard !isTrusted else { return nil }
        let host = kind == .worst ? "media-server-in-the-basement.a-rather-long-name.example.com" : "jellyfin.home"
        let new = Self.print.split(separator: ":").reversed().joined(separator: ":")
        return TrustQuestion(
            title: "This server's certificate has changed",
            text: "\(host) no longer has the certificate you trusted on 1 January 2027. That happens when you renew it or set up the server again. If you did neither, someone else could be answering in its place.",
            facts: [
                TrustFact(name: "Server", value: "\(host):8920", isPrint: false, isOld: false),
                TrustFact(name: "New fingerprint", value: new, isPrint: true, isOld: false),
                TrustFact(name: "The one you trusted", value: Self.print, isPrint: true, isOld: true),
            ],
            note: "Kuragari doesn't connect to this server until you trust the new one, and has sent it nothing. Your downloads still play.",
            no: "Not now", yes: "Trust new certificate", isChanged: true, host: host, port: 8920, fingerprint: new
        )
    }

    override func trust(question: TrustQuestion) -> Bool {
        isTrusted = true
        return true
    }

    override func stopTrusting(seerr: Bool) -> Bool {
        isTrusted = false
        return true
    }

    private static let print = "4B:0E:91:C7:5A:D2:38:F6:1D:A4:73:0C:E9:5F:B8:26:97:3C:E1:08:AB:64:F2:5D:10:C9:7E:43:B6:8A:2F:D5"

    override func cancelSignIn() -> Bool { true }

    override func signOut() async throws {}
    override func lastServer() -> String? { "192.168.1.5:8096" }
    override func lastUser() -> String? { "Demo" }

    private var changedHomeRows: [HomeChoice]?
    private var homeRows: [HomeChoice] {
        get { changedHomeRows ?? usualHomeRows }
        set { changedHomeRows = newValue }
    }
    private var usualHomeRows: [HomeChoice] {
        [
            ("continue", "Continue Watching"), ("next-up", "Next Up"), ("airing", "Airing This Week"), ("favourites", "Favourites"),
            ("latest:Shows", "Recently Added in \(kind == .worst ? names[0] : "Shows")"),
            ("seerr:trending", "Trending"), ("seerr:popular", "Popular"), ("seerr:soon", "Coming Soon"),
        ].map { HomeChoice(key: $0.0, title: $0.1, shown: true, seerr: $0.0.hasPrefix("seerr:"), lists: $0.0 == "airing") }
    }
    private var banner = true
    private var moved = false

    override func homeSettings() -> HomeSettings { HomeSettings(banner: banner, rows: homeRows, custom: moved || homeRows.contains { !$0.shown }) }

    override func setHomeBanner(shown: Bool) throws { banner = shown }

    override func setHomeRow(key: String, shown: Bool) throws {
        if let at = homeRows.firstIndex(where: { $0.key == key }) { homeRows[at].shown = shown }
    }

    override func moveHomeRow(key: String, target: String) throws {
        guard let from = homeRows.firstIndex(where: { $0.key == key }), let to = homeRows.firstIndex(where: { $0.key == target }) else { return }
        homeRows.insert(homeRows.remove(at: from), at: to)
        moved = true
    }

    override func resetHomeRows() throws {
        changedHomeRows = nil
        moved = false
    }

    override func findSettings(query: String) -> [SettingHit] {
        let all: [(String, SettingsPage, String)] = [
            ("Card Size", .appearance, "Appearance"), ("Skip Length", .playback, "Playback"), ("Size", .languages, "Languages and Subtitles"),
            ("Space Limit", .downloads, "Downloads"), ("Rate on a Scale Of", .tracking, "Tracking"), ("Rows on Home", .home, "Home and Discover"),
            ("Rows on Discover", .discover, "Home and Discover"), ("Search Results", .search, "Home and Discover"), ("Libraries", .tracking, "Tracking"), ("Seasons Ticked at First", .seerr, "Seerr"), ("Request the Next Season", .seerr, "Seerr"), ("When to Ask", .seerr, "Seerr"), ("Sign Out", .start, "Settings"),
        ]
        return all.filter { $0.0.localizedCaseInsensitiveContains(query) }.map { SettingHit(title: $0.0, page: $0.1, pageName: $0.2) }
    }

    private var look = LookSettings.first
    override func damageNotice() -> String? { nil }
    override func lookSettings() -> LookSettings { look }
    override func setLookSettings(settings: LookSettings) throws { look = settings }
    private var news = NewsSettings(episodes: false, requests: false, downloads: false)
    override func newsSettings() -> NewsSettings { news }
    override func setNewsSettings(settings: NewsSettings) throws { news = settings }
    private var messages = MessageSettings(sync: true, lists: true, requests: true, downloads: true)
    override func messageSettings() -> MessageSettings { messages }
    override func setMessageSettings(settings: MessageSettings) throws { messages = settings }

    override func lookForNews() async -> [News] { [] }
    override func newsTold() async {}

    override func exportSettings() -> SettingsFile { SettingsFile(name: "kuragari-settings-2026-12-24.json", text: "{}\n") }
    override func askImport(name: String, bytes: Data) throws -> String? {
        if kind == .empty { return nil }
        let options = kind == .worst ? " 3 settings in it can't be used here and stay as now." : ""
        return "\(name) changes 12 settings, including when watched downloads are deleted.\(options)"
    }
    override func importSettings(name: String, bytes: Data) throws { look.accent = 5 }
    override func restoreSettings(old: OldSettings) throws { look.accent = 5 }
    override func resetSettings() throws -> OldSettings? {
        defer { look = LookSettings.first }
        return OldSettings(file: exportSettings(), speedPercent: 100, audioSyncMs: 0)
    }
}
#endif
