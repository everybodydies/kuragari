import BackgroundTasks

/// Looks for new episodes of the shows that auto-download, and for what to
/// notify of, while the app is closed. Sends what was watched offline. Gives
/// iOS the waiting downloads too, if they couldn't start before. iOS decides
/// when, and whether at all.
enum BackgroundLook {
    /// As in Info.plist.
    static let task = "io.github.everybodydies.kuragari.new-episodes"
    private static let notBefore: TimeInterval = 60 * 60

    /// Asks iOS for the next look, or takes that back when nothing needs one.
    static func plan() {
        let app = AppModel.shared
        if app.downloads.hasAuto || app.downloads.isComing || app.news.episodes || app.news.requests { return ask() }
        if app.rust?.progressWaits() == true { return ask() }
        // Unless that is only what it looks like before all is read.
        guard app.rust != nil, app.downloads.page != nil else { return }
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: task)
    }

    private static func ask() {
        let request = BGAppRefreshTaskRequest(identifier: task)
        request.earliestBeginDate = Date(timeIntervalSinceNow: notBefore)
        // Refused while Background App Refresh is off; Settings says so.
        try? BGTaskScheduler.shared.submit(request)
    }

    /// iOS gives the app a moment, perhaps having started it for this.
    static func look() async {
        // First of all: the moment can end before the app has started.
        ask()
        let app = AppModel.shared
        if app.stage == .starting { await app.start() }
        plan()
        async let episodes: Void = app.downloads.lookForEpisodes()
        // First, as a download can take what is left of the moment.
        if app.news.episodes || app.news.requests, let rust = app.rust {
            await Notifications.show(rust.lookForNews())
            await rust.newsTold()
        }
        await episodes
    }
}
