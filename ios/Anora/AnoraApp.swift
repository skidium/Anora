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
                .onAppear { player.onSong = library.played }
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
    var nowPlaying = false

    func path(_ page: Page) -> Binding<[Route]> {
        Binding { self.paths[page] ?? [] } set: { self.paths[page] = $0 }
    }

    func open(_ route: Route) {
        nowPlaying = false
        paths[page, default: []].append(route)
    }
}

struct RootView: View {
    @Environment(Player.self) private var player
    @Environment(Router.self) private var router
    @Namespace private var zoom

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
        .tabBarMinimizeBehavior(.onScrollDown)
        .tabViewBottomAccessory {
            MiniPlayer()
                .matchedTransitionSource(id: "player", in: zoom)
        }
        .fullScreenCover(isPresented: $router.nowPlaying) {
            NowPlayingView()
                .navigationTransition(.zoom(sourceID: "player", in: zoom))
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
    @Environment(Player.self) private var player
    @Environment(Router.self) private var router
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement

    var body: some View {
        HStack(spacing: 10) {
            Button { router.nowPlaying = true } label: {
                HStack(spacing: 10) {
                    Artwork(url: player.track?.thumbnail, size: 32, radius: 6)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(player.track?.title ?? "Not Playing").font(.subheadline.weight(.medium))
                        if placement != .inline, let track = player.track, !track.artistLine.isEmpty {
                            Text(track.artistLine).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .contentShape(.rect)
            }
            .accessibilityIdentifier("mini-player")
            .accessibilityHint("Opens Now Playing")
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill", action: player.toggle)
                .font(.title3)
                .contentTransition(.symbolEffect(.replace))
            if placement != .inline {
                Button("Next", systemImage: "forward.fill", action: player.next).font(.title3)
            }
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.plain)
        .padding(.horizontal, 14)
        .disabled(player.track == nil)
    }
}
