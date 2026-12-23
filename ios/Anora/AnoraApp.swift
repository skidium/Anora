import SwiftUI

@main
struct AnoraApp: App {
    @State private var player = Player()
    @State private var library = Library()
    @State private var router = Router()

    init() {
        let locale = Locale.current
        Task {
            // YouTube's code for the language; one it doesn't know becomes English.
            let _: Nothing? = try? await Core.call(Command(cmd: "locale", hl: locale.language.languageCode?.identifier ?? "en", gl: locale.region?.identifier ?? "US"), on: Core.player)
        }
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(player)
                .environment(library)
                .environment(router)
                .tint(.accent)
                .onAppear { player.library = library }
                .onChange(of: library.songs) { player.showStar() }
        }
    }
}

extension Color {
    static let accent = Color(red: 0.98, green: 0.18, blue: 0.28)
}

extension ShapeStyle where Self == Color {
    static var accent: Color { Color.accent }
}

enum Page: Hashable { case home, new, radio, library, search }

enum Route: Hashable {
    case album(String)
    case playlist(String)
    case artist(String)
    case browse(String, BrowseLink)
    case items(String, [MusicItem])
    case savedSongs
    case saved(String, String)
}

/// Which tab is open and what is pushed on it, so Now Playing can go to an album.
@MainActor @Observable
final class Router {
    var page = Page.home
    var paths: [Page: [Route]] = [:]
    /// Whether Now Playing should be open. It is still on screen (`playerUp`) while it folds away.
    private(set) var nowPlaying = false
    private(set) var playerUp = false
    @ObservationIgnored weak var mini: UIView?

    func showPlayer() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        nowPlaying = true
        still { playerUp = true }
    }

    func hidePlayer() { nowPlaying = false }

    func playerFolded() { if !nowPlaying { still { playerUp = false } } }

    /// The card brings its own animation, so the system's stays out of it.
    private func still(_ change: () -> Void) {
        var plain = Transaction()
        plain.disablesAnimations = true
        withTransaction(plain, change)
    }

    /// Where the mini player sits on the screen.
    func miniFrame(in screen: CGSize) -> CGRect {
        if let mini, mini.window != nil, mini.bounds.width > 100 { return mini.convert(mini.bounds, to: nil) }
        return CGRect(x: 21, y: screen.height - 140, width: screen.width - 42, height: 48)
    }

    func path(_ page: Page) -> Binding<[Route]> {
        Binding { self.paths[page] ?? [] } set: { self.paths[page] = $0 }
    }

    func open(_ route: Route) {
        hidePlayer()
        paths[page, default: []].append(route)
    }
}

struct RootView: View {
    @Environment(Player.self) private var player
    @Environment(Router.self) private var router

    var body: some View {
        @Bindable var router = router
        @Bindable var player = player
        TabView(selection: $router.page) {
            Tab("Home", systemImage: "house.fill", value: Page.home) { stack(.home) { HomeView() } }
            Tab("New", systemImage: "square.grid.2x2.fill", value: Page.new) { stack(.new) { NewView() } }
            Tab("Radio", systemImage: "dot.radiowaves.left.and.right", value: Page.radio) { stack(.radio) { RadioView() } }
            Tab("Library", systemImage: "music.note.square.stack.fill", value: Page.library) { stack(.library) { LibraryView() } }
            Tab("Search", systemImage: "magnifyingglass", value: Page.search, role: .search) { stack(.search) { SearchView() } }
        }
        // Behind the card, VoiceOver would still find it.
        .accessibilityHidden(router.playerUp)
        .tabBarMinimizeBehavior(.onScrollDown)
        .tabViewBottomAccessory {
            MiniPlayer()
        }
        .fullScreenCover(isPresented: Binding { router.playerUp } set: { if !$0 { router.hidePlayer() } }) {
            PlayerCard().presentationBackground(.clear)
        }
        .alert("Can't Play", isPresented: Binding { player.problem != nil } set: { if !$0 { player.problem = nil } }) {
            Button("OK") {}
        } message: {
            Text(player.problem ?? "")
        }
    }

    private func stack(_ page: Page, @ViewBuilder _ root: () -> some View) -> some View {
        NavigationStack(path: router.path(page)) {
            root().navigationDestination(for: Route.self) { route in
                switch route {
                case .album(let id): ListView(command: "album", id: id)
                case .playlist(let id): ListView(command: "playlist", id: id)
                case .artist(let id): ArtistView(id: id)
                case .browse(let title, let link): BrowseView(title: title, link: link)
                case .items(let title, let items): ItemGrid(title: title, items: items)
                case .savedSongs: SavedSongsView()
                case .saved(let title, let kind): SavedItemsView(title: title, kind: kind)
                }
            }
        }
    }
}

struct MiniPlayer: View {
    @Environment(Router.self) private var router
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement

    var body: some View {
        MiniRow(inline: placement == .inline)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            // The card has a copy of its own while it is up.
            .opacity(router.playerUp ? 0 : 1)
            .background { Place(router: router) }
    }

    /// Tells the router where the mini player is, whichever of its places it is in.
    private struct Place: UIViewRepresentable {
        var router: Router

        final class Marker: UIView {
            weak var router: Router?
            override func didMoveToWindow() {
                super.didMoveToWindow()
                if window != nil { router?.mini = self }
            }
        }

        func makeUIView(context: Context) -> Marker {
            let view = Marker()
            view.router = router
            view.isUserInteractionEnabled = false
            return view
        }

        func updateUIView(_ view: Marker, context: Context) {}
    }
}

struct MiniRow: View {
    var inline = false
    /// Off while the big cover flies to its place.
    var cover = true
    @Environment(Player.self) private var player
    @Environment(Router.self) private var router

    var body: some View {
        HStack(spacing: 10) {
            Button(action: router.showPlayer) {
                HStack(spacing: 10) {
                    Artwork(url: player.track?.thumbnail, size: 32, radius: 6).opacity(cover ? 1 : 0)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(player.track?.title ?? "Not Playing").font(.footnote.weight(.semibold))
                        if let track = player.track, !track.artistLine.isEmpty { Text(track.artistLine).font(.caption) }
                    }
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .modifier(SongSwipe())
                }
                .contentShape(.rect)
            }
            .accessibilityIdentifier("mini-player")
            .accessibilityHint("Opens Now Playing")
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill", action: player.toggle)
                .font(.title3)
                .contentTransition(.symbolEffect(.replace))
            if !inline {
                SkipButton(name: "Next", size: 15, action: player.next)
            }
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.plain)
        .padding(.horizontal, 14)
        .disabled(player.track == nil)
    }
}
