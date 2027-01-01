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
    /// It closes into Home's banner, which is less high than the page.
    var closesIntoBanner = false
    /// It starts with a `TitleBackdrop`.
    @ViewBuilder let content: (GeometryProxy) -> Content

    @Environment(\.isNewPage) private var isNewPage
    /// The title has reached the bar, whose ground then keeps it off the clock.
    @State private var titleUnderBar = false
    /// It is on its way into the banner.
    @State private var closes = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
            // iOS lays the banner over the closing page, and it ends in the middle of
            // Play. What is under it would show until the very end, as a bright line.
            // On the screen, not in the page: scrolled down, all of it would go dark.
            .overlay { if closesIntoBanner { dark(from: TitleBackdrop.height(room)).ignoresSafeArea() } }
        }
        // The one of a sheet over the page: the picture would shrink with its room.
        .goesBehindKeyboard()
        .background(Theme.background)
        .background {
            if closesIntoBanner, !reduceMotion {
                Closing { closes = $0 }.accessibilityHidden(true).allowsHitTesting(false)
            }
        }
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

private extension TitlePage {
    /// Over all that is under the picture, which fades to the same black.
    func dark(from height: CGFloat) -> some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [Theme.background.opacity(0), Theme.background], startPoint: .top, endPoint: .bottom)
                .frame(height: height * 0.25)
                .padding(.top, height * 0.75)
            Theme.background
        }
        .opacity(closes ? 1 : 0)
        .animation(closes ? .easeOut(duration: 0.12) : Theme.appear, value: closes)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Says when the page this is on closes for good, and when it stays after all.
/// Not while a finger still pulls it, nor as another page opens over it.
private struct Closing: UIViewControllerRepresentable {
    let tell: (Bool) -> Void

    func makeUIViewController(context _: Context) -> Teller { Teller() }

    func updateUIViewController(_ teller: Teller, context _: Context) { teller.tell = tell }

    final class Teller: UIViewController {
        var tell: (Bool) -> Void = { _ in }

        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            tell(false)
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            guard isGoing, let transitionCoordinator else { return }
            if !transitionCoordinator.isInteractive { tell(true) }
            transitionCoordinator.notifyWhenInteractionChanges { [weak self] now in
                self?.tell(!now.isInteractive && !now.isCancelled)
            }
        }

        /// The page is no longer one of the tab's.
        private var isGoing: Bool {
            guard let pages = navigationController?.viewControllers else { return true }
            var parent: UIViewController? = self
            while let now = parent, !pages.contains(now) { parent = now.parent }
            return parent == nil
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
