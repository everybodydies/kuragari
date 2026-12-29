import KuragariKit
import Observation
import SwiftUI

/// A title's entry on its service while it is open in the list editor.
@Observable
final class EntryModel {
    /// `nil` until it was read.
    private(set) var page: EntryPage?
    /// What the fields say.
    var form = EntryForm(status: "", score: 0, progress: 0, repeat: 0, started: "", finished: "", notes: "") {
        didSet { if form != oldValue { ask() } }
    }
    /// Why it couldn't be read, or a change not be sent.
    var problem: String? { page == nil ? loading.problem : unsent }
    /// Why it couldn't be read, if that can pass.
    var missed: Again? { loading.missed }
    private let loading = Loading()
    /// Why a change couldn't be sent.
    private var unsent: String?
    private(set) var isSending = false
    /// The change is in, or waits for its service.
    private(set) var isDone = false
    private(set) var canSave = false
    /// Closing it would lose something.
    private(set) var isChanged = false
    private(set) var showsFinished = false
    /// What a save changes on the other services, when one editor changes several.
    private(set) var line = ""
    /// The others get all of it, not only what is changed here.
    private(set) var isSame = false

    @ObservationIgnored private var editor: ListEditor?
    @ObservationIgnored private var isClosed = false

    func load(_ pick: EntryPick, _ app: AppModel) async {
        guard page == nil else { return }
        // It may be asked twice, by hand and by itself.
        await loading.load(app, animation: Theme.move, pictures: false, wants: { page == nil }) {
            try await $0.editEntry(id: pick.id, title: pick.title)
        } show: { new in
            editor = new
            show(new.page())
        }
    }

    /// It is read again after a failure.
    func clear() {
        loading.clear()
        unsent = nil
    }

    private func show(_ new: EntryPage) {
        page = new
        form = new.form
        ask()
    }

    /// What follows from the fields.
    private func ask() {
        guard let editor, !isSending else { return }
        canSave = editor.canSave(form: form)
        isChanged = editor.isChanged(form: form)
        showsFinished = editor.showsFinished(status: form.status)
        line = editor.line(form: form)
    }

    func pick(_ status: String, moves: Bool) {
        guard let editor, status != form.status else { return }
        withAnimation(moves ? Theme.move : nil) { form = editor.pick(form: form, status: status) }
    }

    func setSame(_ same: Bool) {
        editor?.setSame(same: same)
        withAnimation(Theme.appear) {
            isSame = same
            ask()
        }
    }

    func save(_ app: AppModel) { send(app) { [form] in try await $0.save(form: form) } }
    func remove(_ app: AppModel) { send(app) { [form] in try await $0.remove(form: form) } }

    /// Goes on when the sheet is closed meanwhile. The Rust side says how it
    /// went, but for a failure.
    private func send(_ app: AppModel, _ change: @escaping (ListEditor) async throws -> Void) {
        guard let editor, !isSending else { return }
        isSending = true
        withAnimation(Theme.appear) { unsent = nil }
        Task {
            var failed: String?
            do {
                try await change(editor)
            } catch {
                failed = AppModel.message(of: error)
            }
            guard let failed else {
                // Still busy, or all of it would light up again as the sheet goes.
                isDone = true
                return
            }
            isSending = false
            if isClosed {
                app.toasts.say(failed, error: true)
            } else {
                withAnimation(Theme.appear) {
                    unsent = failed
                    // Part of it may be in.
                    show(editor.page())
                }
            }
        }
    }

    func close() { isClosed = true }
}
