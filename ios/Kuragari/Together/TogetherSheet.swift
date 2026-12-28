import KuragariKit
import SwiftUI

/// Opens the sheet to watch with others, and says when they are.
struct TogetherButton: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let together = app.together
        Button { together.shows = true } label: {
            Label("Watch Together", systemImage: together.group == nil ? "person.2" : "person.2.fill")
        }
        .accessibilityValue(together.group.map { "In \($0.name), \($0.status)" } ?? "")
    }
}

/// The groups on the server to join, a new one to start, or the group this
/// iPhone is in.
struct TogetherSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var name = ""

    private var together: TogetherModel { app.together }

    var body: some View {
        NavigationStack {
            List {
                if let group = together.group {
                    inside(group)
                } else {
                    outside
                }
            }
            .settingsList()
            .pullsToRefresh { await together.look() }
            .navigationTitle(together.group?.name ?? "Watch Together")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } }
            }
        }
        .tint(Theme.accent)
        .showsToasts()
        .task(id: together.group == nil) { await together.look() }
        .sensoryFeedback(.success, trigger: together.group?.id) { old, new in old == nil && new != nil }
    }

    // MARK: In no group

    @ViewBuilder private var outside: some View {
        Section {
            if let problem = together.listProblem {
                SheetFailure(message: problem) { Task { await together.look() } }
            } else if let groups = together.groups {
                if groups.isEmpty {
                    Text("No groups yet. Start one, and others can join it here.").foregroundStyle(Theme.secondary)
                }
                ForEach(groups, id: \.id) { row($0) }
            } else {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Looking for groups").foregroundStyle(Theme.secondary)
                }
            }
        } header: {
            Text("Groups on This Server")
        } footer: {
            if together.groups?.isEmpty == false {
                Text(app.playing == nil
                    ? "Joining plays what the group is watching."
                    : "Joining stops what you're watching and plays what the group is watching.")
            }
        }
        Section {
            TextField("Group name", text: $name, prompt: Text("Name (optional)").foregroundStyle(Theme.secondary))
                .submitLabel(.go)
                .onSubmit { together.create(name) }
            Button { together.create(name) } label: {
                HStack {
                    Text("Create Group").fontWeight(.semibold)
                    Spacer()
                    if together.work == .creating { ProgressView() }
                }
            }
        } header: {
            Text("Start a Group")
        } footer: {
            Text(app.playing == nil
                ? "What you play then starts for everyone in the group. Others find it here, under Watch Together, on the same server."
                : "What you're watching goes on in the group. Others find it here, under Watch Together, on the same server.")
        }
        .disabled(together.work != nil)
    }

    private func row(_ group: WatchGroup) -> some View {
        let large = textSize.isAccessibilitySize
        let layout = large ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 12))
        return Button { together.join(group.id) } label: {
            layout {
                StateMark(state: group.state)
                VStack(alignment: .leading, spacing: 2) {
                    Text(group.name).foregroundStyle(Theme.text)
                    Text("\(group.status) · \(group.members)").font(.subheadline).foregroundStyle(Theme.secondary)
                }
                .lineLimit(large ? 4 : 2)
                .frame(maxWidth: .infinity, alignment: .leading)
                if together.work == .joining(group.id) {
                    ProgressView()
                } else {
                    Text("Join").fontWeight(.semibold).foregroundStyle(Theme.accent)
                }
            }
            .contentShape(.rect)
        }
        .disabled(together.work != nil)
        .accessibilityLabel("Join \(group.name)")
        .accessibilityValue("\(group.status). \(group.members)")
    }

    // MARK: In a group

    @ViewBuilder private func inside(_ group: Together) -> some View {
        let playing = app.look.hideSpoilers ? group.safeNowPlaying : group.nowPlaying
        Section {
            HStack(spacing: 12) {
                StateMark(state: group.state)
                VStack(alignment: .leading, spacing: 2) {
                    if !playing.isEmpty { Text(playing) }
                    Text(group.status)
                        .font(playing.isEmpty ? .body : .subheadline)
                        .foregroundStyle(playing.isEmpty ? Theme.text : Theme.secondary)
                }
            }
            .accessibilityElement(children: .combine)
            if group.canWatch {
                Button("Watch") { together.watch() }.fontWeight(.semibold)
            }
        } footer: {
            Text("Anyone in the group can play, pause and seek, and it happens for everyone. Anything you play now plays for the group.")
        }
        Section {
            // Someone on two devices is there once.
            ForEach(group.members, id: \.name) { member in
                HStack(spacing: 12) {
                    Portrait(initials: member.initials, address: nil, side: 32)
                    Text(member.name)
                }
            }
        } header: {
            Text(group.members.count == 1 ? "1 person" : "\(group.members.count) people")
        }
        Section {
            Button(role: .destructive) { together.leave() } label: {
                HStack {
                    Text("Leave Group").foregroundStyle(Theme.danger)
                    Spacer()
                    if together.work == .leaving { ProgressView() }
                }
            }
            .disabled(together.work != nil)
        }
    }
}

/// What a group is doing: the words beside it say so too.
private struct StateMark: View {
    let state: WatchState

    var body: some View {
        Group {
            switch state {
            case .playing: Image(systemName: "play.fill").foregroundStyle(Theme.success)
            case .paused: Image(systemName: "pause.fill").foregroundStyle(Theme.secondary)
            case .waiting: ProgressView()
            case .idle: Image(systemName: "film").foregroundStyle(Theme.secondary)
            }
        }
        .font(.footnote)
        // Larger, it would grow out of the circle.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .frame(width: 32, height: 32)
        .background(Theme.field, in: .circle)
        .accessibilityHidden(true)
    }
}
