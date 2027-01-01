import SwiftUI

extension EnvironmentValues {
    /// Scrolls the title's page this is on.
    @Entry var titlePage: ScrollViewProxy?
}

/// The page of a title, in the library or not: it scrolls from under the bar,
/// which only gets its ground and the title once those have gone up to it.
struct TitlePage<Content: View>: View {
    let title: String
    /// The top is scrolled away, and what arrives there would push down what is
    /// being read.
    @Binding var titleGone: Bool
    /// It starts with a `TitleBackdrop`.
    @ViewBuilder let content: (GeometryProxy) -> Content

    @Environment(\.isNewPage) private var isNewPage
    /// The title has reached the bar, whose ground then keeps it off the clock.
    @State private var titleUnderBar = false

    var body: some View {
        GeometryReader { room in
            ScrollViewReader { page in
                ScrollView {
                    VStack(alignment: .leading, spacing: 28) { content(room) }
                        .padding(.bottom, Theme.pageEnd)
                        .environment(\.titlePage, page)
                        // The page still scrolls and closes.
                        .allowsHitTesting(!isNewPage)
                }
            }
            .clearsFinishedCard()
            .ignoresSafeArea(edges: .top)
            .onScrollGeometryChange(for: Bool.self) { [top = TitleBackdrop.titleTop(room), bar = room.safeAreaInsets.top] in
                $0.contentOffset.y > top + 40 - bar
            } action: { _, gone in
                titleGone = gone
            }
            .onScrollGeometryChange(for: Bool.self) { [top = TitleBackdrop.titleTop(room), bar = room.safeAreaInsets.top] in
                $0.contentOffset.y > top - bar
            } action: { _, under in
                titleUnderBar = under
            }
            // Not refreshed by pulling: at the top that closes the page.
            .keepsPlace()
        }
        // The one of a sheet over the page: the picture would shrink with its room.
        .goesBehindKeyboard()
        .background(Theme.background)
        .navigationBarTitleDisplayMode(.inline)
        // Over the picture the bar would be a grey band.
        .plainTopBar(!titleUnderBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                Text(title)
                    .font(.headline)
                    .lineLimit(1)
                    .opacity(titleGone ? 1 : 0)
                    .animation(Theme.appear, value: titleGone)
                    .accessibilityHidden(!titleGone)
            }
        }
    }
}

/// The large picture at the top of a title's page, with the title on its lower
/// part. What follows it in a `VStack` with a spacing of 18 starts there.
struct TitleBackdrop: View {
    let address: String?
    /// The card's own picture, so the page doesn't open dark.
    let early: Route.Picture?
    let room: GeometryProxy

    static func height(_ room: GeometryProxy) -> CGFloat {
        // All of the page, also what's behind the tab bar: as a keyboard with a
        // "Done" over it goes, the room is taller for a moment, by just as much
        // as the inset at the bottom is smaller.
        let full = room.size.height + room.safeAreaInsets.top + room.safeAreaInsets.bottom
        return min(max(room.size.width * 1.2, 260), full * 0.5)
    }

    /// The title is on the lower part of the picture.
    static func titleTop(_ room: GeometryProxy) -> CGFloat { height(room) * 0.6 }

    private var height: CGFloat { Self.height(room) }

    var body: some View {
        Artwork(address: address, side: max(room.size.width, height * 1.78), symbol: "", ground: .clear)
            .background {
                if let early { Artwork(address: early.address, side: early.side, symbol: "") }
            }
            .background(Theme.raised)
            .frame(height: height)
            .overlay {
                LinearGradient(
                    stops: [
                        .init(color: Theme.background.opacity(0.35), location: 0),
                        .init(color: Theme.background.opacity(0), location: 0.25),
                        .init(color: Theme.background.opacity(0), location: 0.35),
                        // White words are on it from here on, also on a bright one.
                        .init(color: Theme.background.opacity(0.45), location: 0.57),
                        .init(color: Theme.background.opacity(0.8), location: 0.77),
                        .init(color: Theme.background, location: 1),
                    ],
                    startPoint: .top, endPoint: .bottom
                )
                // Past the picture's sides too, for the same reason as below.
                .padding(.horizontal, -2)
            }
            // As the page grows out of its card, the picture can end a pixel under
            // the fade, which shows as a bright line. So the black goes on past it.
            .overlay(alignment: .bottom) {
                Theme.background.frame(height: 4).offset(y: 2).padding(.horizontal, -2)
            }
            .padding(.leading, -room.safeAreaInsets.leading)
            .padding(.trailing, -room.safeAreaInsets.trailing)
            .padding(.bottom, Self.titleTop(room) - height - 18 - (TitleLogo.room.height - 50))
    }
}

/// A line under the main button that opens a menu: which file, which quality.
struct MenuLine: View {
    let text: String
    /// Room for a finger over and under the words, however many lines they take.
    /// The menu can take it off again to stand close to the lines around it.
    var reach = 0.0

    var body: some View {
        // The arrows follow the last word, so words on two lines stay centred.
        Text("\(text)\u{a0}\(Text(Image(systemName: "chevron.up.chevron.down")).font(.caption))")
            .multilineTextAlignment(.center)
            .font(.subheadline)
            .foregroundStyle(Theme.secondary)
            .padding(.vertical, reach)
            .frame(minHeight: 44)
            .contentShape(.rect)
    }
}
