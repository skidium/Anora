import SwiftUI

/// One of each for the screens and for the widgets, which can start the app without a screen.
@MainActor
enum Shared {
    static let library = Library()
    static let player: Player = {
        let player = Player()
        player.library = library
        return player
    }()
}

@main
struct AnoraApp: App {
    @State private var player = Shared.player
    @State private var library = Shared.library
    @State private var router = Router()

    var body: some Scene {
        WindowGroup {
            RootView()
                .modifier(AccountsStart())
                .environment(player)
                .environment(library)
                .environment(router)
                .tint(.accent)
                .preferredColorScheme(library.mobile.choices.scheme)
                .task { await library.mobile.start() }
                .onChange(of: library.mobile.choices.showLyrics) { player.reloadLyrics() }
                .onChange(of: library.mobile.preferSyllables) { Task { await library.mobile.sendOptions() }; player.reloadLyrics() }
                .onChange(of: library.mobile.lyricOrder) { Task { await library.mobile.sendOptions() }; player.reloadLyrics() }
                .onChange(of: library.mobile.disabledLyrics) { Task { await library.mobile.sendOptions() }; player.reloadLyrics() }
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
    /// The app's own pages. They are routes too: a page pushed around the path
    /// comes up a second time when something on it is opened.
    case settings, signIn, lyricSources, editedSongs
    case ownPlaylists, ownPlaylist(UUID), accountPlaylists(Account)
    case downloads, localFiles, shared, navidrome, history, wrapped
    /// A page that grows out of the cover it was opened by, and shrinks back into it.
    indirect case zoom(Route, String, Namespace.ID)
}

/// Which tab is open and what is pushed on it, so Now Playing can go to an album.
@MainActor @Observable
final class Router {
    var page = Page.home
    var paths: [Page: [Route]] = [:]
    /// Whether Now Playing should be open. It is still on screen (`playerUp`) while it folds away.
    private(set) var nowPlaying = false
    private(set) var playerUp = false
    /// Whether the card stands in for the mini player, as it does until it has all but come down to it.
    private(set) var miniAway = false
    @ObservationIgnored weak var mini: UIView?
    @ObservationIgnored private weak var hidden: UIView?

    func showPlayer() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        nowPlaying = true
        still {
            playerUp = true
            miniAway = true
        }
    }

    func hidePlayer() { nowPlaying = false }

    /// The mini player is there again, under the card that goes from over it.
    func showMini() {
        guard !nowPlaying else { return }
        hidden?.alpha = 1
        still { miniAway = false }
    }

    /// The mini player goes along with the card, so it's pulled down and springs back as one.
    func carryMini(by y: CGFloat) {
        if !nowPlaying { hidden?.transform = CGAffineTransform(translationX: 0, y: y) }
    }

    func playerFolded() {
        guard !nowPlaying else { return }
        hidden?.transform = .identity
        still { playerUp = false }
    }

    /// Takes the mini player's glass away while the card stands in for it:
    /// the card dips below that place on its way down, and would bare an empty bar.
    func hideMini() {
        guard var bar: UIView = mini else { return }
        let height = bar.bounds.height
        while let around = bar.superview, around.bounds.height < height + 24 { bar = around }
        bar.alpha = 0
        hidden = bar
    }

    /// The card brings its own animation, so the system's stays out of it.
    private func still(_ change: () -> Void) {
        var plain = Transaction()
        plain.disablesAnimations = true
        withTransaction(plain, change)
    }

    /// Where the mini player sits on the screen.
    func miniFrame(in screen: CGSize) -> CGRect {
        if let mini, mini.window != nil, mini.bounds.width > 100 {
            return mini.convert(mini.bounds, to: nil).offsetBy(dx: 0, dy: -(hidden?.transform.ty ?? 0))
        }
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
    @Environment(Router.self) private var router
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        @Bindable var router = router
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
            // Over dark covers the system would turn its words white, though the glass stays light.
            MiniPlayer().environment(\.colorScheme, scheme)
        }
        .fullScreenCover(isPresented: Binding { router.playerUp } set: { if !$0 { router.hidePlayer() } }) {
            PlayerCard().presentationBackground(.clear)
        }
        // Shown from here it would close the player, which shows its own.
        .modifier(ProblemAlert(active: !router.playerUp))
    }

    private func stack(_ page: Page, @ViewBuilder _ root: () -> some View) -> some View {
        NavigationStack(path: router.path(page)) {
            root().navigationDestination(for: Route.self) { route in
                Group {
                    if case .zoom(let page, let id, let place) = route {
                        PageView(route: page).navigationTransition(.zoom(sourceID: id, in: place))
                    } else {
                        PageView(route: route)
                    }
                }
                // A large title would stand in its place before the page has come in.
                .navigationBarTitleDisplayMode(.inline)
            }
        }
    }
}

private struct PageView: View {
    var route: Route

    var body: some View {
        switch route {
        case .album(let id): ListView(command: "album", id: id)
        case .playlist(let id): ListView(command: "playlist", id: id)
        case .artist(let id): ArtistView(id: id)
        case .browse(let title, let link): BrowseView(title: title, link: link)
        case .items(let title, let items): ItemGrid(title: title, items: items)
        case .savedSongs: SavedSongsView()
        case .saved(let title, let kind): SavedItemsView(title: title, kind: kind)
        case .settings: MobileSettingsView()
        case .signIn: SignInView()
        case .lyricSources: LyricSourcesView()
        case .editedSongs: EditedSongsView()
        case .ownPlaylists: PersonalPlaylistsView()
        case .ownPlaylist(let id): PersonalPlaylistView(id: id)
        case .accountPlaylists(let account): AccountPlaylistsView(account: account)
        case .downloads: DownloadsView()
        case .localFiles: LocalFilesView()
        case .shared: SharedFilesView()
        case .navidrome: NavidromeView()
        case .history: HistoryView()
        case .wrapped: WrappedView()
        case .zoom: EmptyView()
        }
    }
}

struct ProblemAlert: ViewModifier {
    var active: Bool
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library

    func body(content: Content) -> some View {
        let phone = library.mobile.phone
        content.alert(phone.notice?.title ?? "", isPresented: Binding { active && phone.notice != nil } set: { if !$0 { phone.notice = nil } }) {
            Button("OK") {}
        } message: {
            Text(phone.notice?.text ?? "")
        }
        .alert("Can't Play", isPresented: Binding { active && player.problem != nil } set: { if !$0 { player.problem = nil } }) {
            Button("OK") {}
        } message: {
            Text(player.problem ?? "")
        }
    }
}

struct MiniPlayer: View {
    @Environment(Router.self) private var router
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement

    var body: some View {
        MiniRow(inline: placement == .inline)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            // Moves as one with the bar around it.
            .geometryGroup()
            // The card has a copy of its own while it is up.
            .opacity(router.miniAway ? 0 : 1)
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
    @Environment(\.colorScheme) private var scheme
    @Environment(Player.self) private var player
    @Environment(Router.self) private var router

    var body: some View {
        HStack(spacing: 0) {
            Button(action: router.showPlayer) {
                HStack(spacing: 8) {
                    Artwork(url: player.track?.thumbnail, size: 30, radius: 6).opacity(cover ? 1 : 0)
                    SongName(style: .mini)
                }
                .contentShape(.rect)
            }
            .accessibilityIdentifier("mini-player")
            .accessibilityHint("Opens Now Playing")
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill", action: player.toggle)
                .font(.title3)
                .contentTransition(.symbolEffect(.replace))
                .buttonStyle(TransportStyle(side: 44, disc: 0))
            // Stays in its place beside Play and fades there as the bar gets short.
            SkipButton(name: "Next", size: 14, side: 44, disc: 0, action: player.next)
                // The bar's glass draws a shape in the system's own colours paler than the symbol beside it.
                .foregroundStyle(scheme == .dark ? Color.white : .black)
                .compositingGroup()
                .frame(width: 46, height: 44)
                .animation(.easeOut(duration: 0.2)) { $0.opacity(inline ? 0 : 1) }
                .frame(width: inline ? 0 : 46, alignment: .leading)
                .allowsHitTesting(!inline)
                .accessibilityHidden(inline)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.plain)
        .padding(.leading, 16)
        .padding(.trailing, 8)
        .disabled(player.track == nil)
    }
}
