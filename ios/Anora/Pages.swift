import SwiftUI

struct HomeView: View {
    @Environment(Library.self) private var library
    /// Another account has another home page.
    @AppStorage("signIns") private var signIns = 0

    var body: some View {
        Loading {
            await library.mobile.start()
            return try await Core.page(Command(cmd: "home")) as HomePage
        } content: { page in
            let shelves = page.shelves.music
            let top = shelves.firstIndex { $0.layout == "square" }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 30) {
                    if let top {
                        VStack(alignment: .leading, spacing: 10) {
                            ShelfTitle(title: "Top Picks for You")
                            TopPicks(items: shelves[top].items)
                        }
                    }
                    if !library.recent.isEmpty {
                        SongShelf(title: "Recently Played", tracks: library.recent)
                    }
                    ForEach(Array(shelves.enumerated()), id: \.offset) { i, shelf in
                        if i != top { ShelfView(shelf: shelf) }
                    }
                }
                .padding(.vertical, 12)
            }
        }
        .id("\(signIns) \(library.mobile.feeds)")
        .navigationTitle("Home")
        .toolbarTitleDisplayMode(.inlineLarge)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink { MobileSettingsView() } label: { Label("Settings", systemImage: "gearshape") }
            }
        }
    }
}

/// Songs shown as covers.
struct SongShelf: View {
    var title: String
    var tracks: [Track]

    var body: some View {
        ShelfView(shelf: Shelf(title: title, layout: "square", items: tracks.prefix(20).map { track in
            MusicItem(kind: "song", id: track.videoId, title: track.title, subtitle: track.artistLine, artists: track.artists, album: track.album,
                      thumbnail: track.thumbnail, wide: false, durationSec: track.durationSec, explicit: track.explicit)
        }))
    }
}

/// The tall cards at the top of Home: a cover running into a panel of its own colour.
struct TopPicks: View {
    var items: [MusicItem]
    @Namespace private var place

    var body: some View {
        ScrollView(.horizontal) {
            LazyHStack(spacing: 14) {
                ForEach(items, id: \.id) { item in
                    if let route = item.route(from: place) {
                        NavigationLink(value: route) {
                            VStack(spacing: 0) {
                                Picture(url: item.thumbnail, pixels: 720).frame(width: 240, height: 240)
                                VStack(spacing: 3) {
                                    Text(item.title).font(.subheadline.weight(.semibold))
                                    Text(item.line).font(.footnote).opacity(0.75)
                                }
                                .lineLimit(2)
                                .multilineTextAlignment(.center)
                                .foregroundStyle(.white)
                                .padding(.horizontal, 14)
                                .frame(width: 240, height: 84)
                                .background {
                                    BlurredPicture(url: item.thumbnail).overlay(.black.opacity(0.35))
                                }
                                .clipped()
                            }
                            .clipShape(.rect(cornerRadius: 14, style: .continuous))
                            .zoomSource(item, place, radius: 14)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("top-pick")
                    }
                }
            }
            .scrollTargetLayout()
        }
        .shelfScrolling()
    }
}

struct NewView: View {
    @Environment(Library.self) private var library

    var body: some View {
        Loading { try await Core.page(Command(cmd: "explore")) as BrowsePage } content: { page in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 30) {
                    if let albums = page.shelves.music.first(where: { $0.layout == "square" }) { Featured(items: Array(albums.items.prefix(6))) }
                    ForEach(Array(page.shelves.music.enumerated()), id: \.offset) { ShelfView(shelf: $1) }
                }
                .padding(.vertical, 12)
            }
        }
        .id(library.mobile.feeds)
        .navigationTitle("New")
        .toolbarTitleDisplayMode(.inlineLarge)
    }
}

/// The wide cards that open New, with their words above the picture.
struct Featured: View {
    var items: [MusicItem]
    @Namespace private var place

    var body: some View {
        ScrollView(.horizontal) {
            LazyHStack(spacing: 12) {
                ForEach(items, id: \.id) { item in
                    if let route = item.route(from: place) {
                        NavigationLink(value: route) {
                            VStack(alignment: .leading, spacing: 1) {
                                Text("NEW RELEASE").font(.caption2.weight(.semibold)).foregroundStyle(.secondary)
                                Text(item.title).font(.title3)
                                Text(item.line).font(.title3).foregroundStyle(.secondary)
                                Picture(url: item.thumbnail, pixels: 1200)
                                    .aspectRatio(1.5, contentMode: .fit)
                                    .clipShape(.rect(cornerRadius: 10, style: .continuous))
                                    .zoomSource(item, place, radius: 10)
                                    .padding(.top, 6)
                            }
                            .lineLimit(1)
                        }
                        .buttonStyle(.plain)
                        .containerRelativeFrame(.horizontal)
                    }
                }
            }
            .scrollTargetLayout()
        }
        .shelfScrolling()
    }
}

struct RadioView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library

    var body: some View {
        // A station grows out of a song, so the songs already known here come first.
        let seeds = library.recent + library.songs.filter { !library.recent.contains($0) }
        ScrollView {
            if seeds.isEmpty {
                ContentUnavailableView("No Stations Yet", systemImage: "dot.radiowaves.left.and.right",
                                       description: Text("Play a song, and a station of music like it appears here."))
                    .padding(.top, 120)
            } else {
                LazyVStack(alignment: .leading, spacing: 14) {
                    ShelfTitle(title: "Stations for You")
                    ForEach(seeds.prefix(30), id: \.videoId) { track in
                        Button { player.station(track) } label: {
                            HStack(spacing: 14) {
                                Artwork(url: track.thumbnail, size: 84, radius: 10)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text("\(track.title) Station").font(.headline)
                                    Text(track.artistLine).font(.subheadline).foregroundStyle(.secondary)
                                }
                                .lineLimit(2)
                                Spacer()
                                Image(systemName: "play.circle.fill").font(.title).symbolRenderingMode(.hierarchical).foregroundStyle(.accent)
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .padding(.horizontal, 20)
                    }
                }
                .padding(.vertical, 12)
            }
        }
        .navigationTitle("Radio")
        .toolbarTitleDisplayMode(.inlineLarge)
    }
}

struct SearchCategories: View {
    var body: some View {
        Loading { try await Core.page(Command(cmd: "moods")) as [CategoryGroup] } content: { groups in
            ScrollView {
                LazyVGrid(columns: [GridItem(spacing: 12), GridItem()], spacing: 12) {
                    ForEach(groups, id: \.title) { group in
                        Section {
                            ForEach(group.categories, id: \.link) { category in
                                NavigationLink(value: Route.browse(category.title, category.link)) {
                                    Text(category.title)
                                        .font(.subheadline.bold())
                                        .foregroundStyle(.white)
                                        .shadow(color: .black.opacity(0.3), radius: 3)
                                        .frame(maxWidth: .infinity, minHeight: 104, alignment: .bottomLeading)
                                        .padding(12)
                                        .background(Color(tile: category.color).gradient, in: .rect(cornerRadius: 12, style: .continuous))
                                }
                                .buttonStyle(.plain)
                                .accessibilityIdentifier("category")
                            }
                        } header: {
                            Text(group.title).font(.title2.bold()).frame(maxWidth: .infinity, alignment: .leading).padding(.top, 6)
                        }
                    }
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 8)
            }
        }
    }
}

struct SearchView: View {
    var body: some View {
        FinderView(cmd: "search", prompt: "Artists, Songs, Lyrics, and More") { SearchCategories() }
            .navigationTitle("Search")
            .toolbarTitleDisplayMode(.inlineLarge)
    }
}

/// A search field and what it found; `idle` shows while nothing is typed.
struct FinderView<Idle: View>: View {
    var cmd: String
    var prompt: String
    @ViewBuilder var idle: Idle

    private enum Scope: String, CaseIterable { case top = "Top Results", songs = "Songs", albums = "Albums", artists = "Artists", playlists = "Playlists" }

    @Environment(Player.self) private var player
    @State private var text = ""
    @State private var scope = Scope.top
    @State private var results: SearchResults?
    @State private var error: String?

    var body: some View {
        Group {
            if text.trimmingCharacters(in: .whitespaces).isEmpty {
                idle
            } else if let error {
                ContentUnavailableView("Can't Search", systemImage: "wifi.exclamationmark", description: Text(error))
            } else if let results {
                found(results)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .searchable(text: $text, prompt: Text(prompt))
        .task(id: text) {
            let q = text.trimmingCharacters(in: .whitespaces)
            error = nil
            guard !q.isEmpty else {
                results = nil
                return
            }
            // Wait for a pause in the typing: Google blocks connections that search too often.
            try? await Task.sleep(for: .milliseconds(700))
            guard !Task.isCancelled else { return }
            do {
                let new: SearchResults = try await Core.page(Command(cmd: cmd, q: q))
                if !Task.isCancelled { results = new }
            } catch {
                if !Task.isCancelled { self.error = error.localizedDescription }
            }
        }
    }

    private func found(_ r: SearchResults) -> some View {
        ScrollView {
            ScrollView(.horizontal) {
                HStack(spacing: 8) {
                    ForEach(Scope.allCases, id: \.self) { s in
                        Button(s.rawValue) { scope = s }
                            .font(.subheadline.weight(.medium))
                            .padding(.horizontal, 14)
                            .padding(.vertical, 8)
                            .foregroundStyle(scope == s ? .white : .primary)
                            .background(scope == s ? AnyShapeStyle(.accent) : AnyShapeStyle(.quaternary), in: .capsule)
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(scope == s ? .isSelected : [])
                    }
                }
            }
            .scrollIndicators(.hidden)
            .contentMargins(.horizontal, 20, for: .scrollContent)
            let items = switch scope {
            case .top: unique(r.top + r.songs.prefix(6) + r.artists.prefix(2) + r.albums.prefix(4) + r.playlists.prefix(3))
            case .songs: r.songs
            case .albums: r.albums
            case .artists: r.artists
            case .playlists: r.playlists
            }
            if items.isEmpty {
                ContentUnavailableView.search(text: text).padding(.top, 80)
            }
            LazyVStack(spacing: 0) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    if let track = item.track {
                        TrackRow(track: track) { player.play(track, source: .search) }
                    } else {
                        ItemRow(item: item)
                    }
                    Divider().padding(.leading, 60)
                }
            }
            .padding(.horizontal, 20)
        }
        .scrollDismissesKeyboard(.immediately)
    }

    private func unique(_ items: [MusicItem]) -> [MusicItem] {
        var seen = Set<String>()
        return items.filter { seen.insert($0.id).inserted }
    }
}

extension Color {
    /// YouTube's 0xRRGGBB, deepened where it's too pale for white words.
    init(tile rgb: UInt32) {
        let color = UIColor(red: CGFloat(rgb >> 16 & 0xFF) / 255, green: CGFloat(rgb >> 8 & 0xFF) / 255, blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
        var (hue, saturation, brightness): (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
        color.getHue(&hue, saturation: &saturation, brightness: &brightness, alpha: nil)
        // Greys stay grey.
        let grey = saturation < 0.1
        self.init(hue: hue, saturation: grey ? saturation : max(saturation, 0.7), brightness: min(brightness, grey ? 0.5 : 0.72))
    }
}

/// An album, artist or playlist as a row.
struct ItemRow: View {
    var item: MusicItem
    @Environment(Player.self) private var player

    var body: some View {
        if let route = item.route {
            NavigationLink(value: route) {
                HStack(spacing: 12) {
                    Artwork(url: item.thumbnail, size: 48, radius: 6, round: item.isArtist)
                        .overlay { if player.isPlaying(item) { PlayingCover(radius: item.isArtist ? 24 : 6) } }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(item.title)
                        Text(item.isArtist ? "Artist" : item.subtitle).font(.footnote).foregroundStyle(.secondary)
                    }
                    .lineLimit(1)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                }
                .padding(.vertical, 6)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("result-\(item.kind)")
        }
    }
}

struct BrowseView: View {
    var title: String
    var link: BrowseLink

    var body: some View {
        Loading { try await Core.page(Command(cmd: "browse", id: link.browseId, params: link.params)) as BrowsePage } content: { page in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 30) {
                    ForEach(Array(page.shelves.music.enumerated()), id: \.offset) { ShelfView(shelf: $1) }
                    if !page.grid.isEmpty { ItemGridContent(items: page.grid) }
                    if !page.tracks.isEmpty { TrackList(tracks: page.tracks, source: QueueSource(title: title, kind: "playlist", id: link.browseId)) }
                }
                .padding(.vertical, 12)
            }
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: - Library

struct LibraryView: View {
    @Environment(Library.self) private var library

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                row("Playlists", "music.note.list", .saved("Playlists", "playlist"))
                row("Artists", "music.microphone", .saved("Artists", "artist"))
                row("Albums", "square.stack", .saved("Albums", "album"))
                row("Songs", "music.note", .savedSongs)
                MobileLibraryLinks()
            }
            .padding(.horizontal, 20)
            if library.items.isEmpty {
                ContentUnavailableView("Your Library Is Empty", systemImage: "music.note.square.stack",
                                       description: Text("Albums, playlists and artists you add show up here."))
                    .padding(.top, 40)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    ShelfTitle(title: "Recently Added")
                    ItemGridContent(items: Array(library.items.prefix(30)))
                }
                .padding(.vertical, 26)
            }
        }
        .navigationTitle("Library")
        .toolbarTitleDisplayMode(.inlineLarge)
    }

    private func row(_ title: String, _ icon: String, _ route: Route) -> some View {
        NavigationLink(value: route) {
            LibraryRowLabel(title: title, icon: icon)
        }
        .buttonStyle(.plain)
    }
}

struct SavedSongsView: View {
    @Environment(Library.self) private var library

    var body: some View {
        ScrollView {
            PlayButtons(tracks: library.songs, source: .library).padding(20)
            TrackList(tracks: library.songs, source: .library)
        }
        .overlay {
            if library.songs.isEmpty { ContentUnavailableView("No Songs", systemImage: "music.note", description: Text("Songs you add show up here.")) }
        }
        .navigationTitle("Songs")
    }
}

struct SavedItemsView: View {
    var title: String
    var kind: String
    @Environment(Library.self) private var library

    var body: some View {
        let items = library.items(kind)
        ScrollView {
            if kind == "artist" {
                LazyVStack(spacing: 0) {
                    ForEach(items, id: \.id) { item in
                        ItemRow(item: item)
                        Divider().padding(.leading, 60)
                    }
                }
                .padding(.horizontal, 20)
            } else {
                ItemGridContent(items: items).padding(.vertical, 12)
            }
        }
        .overlay {
            if items.isEmpty { ContentUnavailableView("No \(title)", systemImage: "music.note.square.stack", description: Text("\(title) you add show up here.")) }
        }
        .navigationTitle(title)
    }
}

// MARK: - Album, playlist, artist

struct PlayButtons: View {
    var tracks: [Track]
    var source: QueueSource
    @Environment(Player.self) private var player

    var body: some View {
        HStack(spacing: 14) {
            button("Play", "play.fill") { player.play(tracks, source: source, shuffle: false) }
            button("Shuffle", "shuffle") { player.shuffle(tracks, source: source) }
        }
        .disabled(!tracks.contains(where: \.playable))
    }

    private func button(_ title: String, _ icon: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: icon).font(.headline).foregroundStyle(.accent).frame(maxWidth: .infinity, minHeight: 48)
                .background(.quaternary.opacity(0.7), in: .capsule)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("\(title.lowercased())-all")
    }
}

struct ListView: View {
    /// "album" or "playlist".
    var command: String
    var id: String
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var copying = false

    var body: some View {
        Loading { try await Core.page(Command(cmd: command, id: id)) as ListPage } content: { page in
            let album = command == "album"
            let source = QueueSource(title: page.header.title, kind: album ? "album" : "playlist", id: page.id)
            ScrollView {
                VStack(spacing: 4) {
                    Artwork(url: page.header.thumbnail, size: 258, radius: 10)
                        .shadow(color: .black.opacity(0.25), radius: 18, y: 10)
                        .padding(.bottom, 14)
                    Text(page.header.title).font(.title2.bold()).multilineTextAlignment(.center)
                    if let artist = page.header.artists.first {
                        NavigationLink(value: Route.artist(artist.id ?? "name:\(artist.name)")) {
                            Text(page.header.artists.map(\.name).formatted(.list(type: .and, width: .narrow))).font(.title3).foregroundStyle(.accent)
                        }
                    }
                    Text(page.header.subtitle).font(.caption.weight(.medium)).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    PlayButtons(tracks: page.tracks, source: source).padding(.top, 14)
                    if let about = page.header.description, !about.isEmpty {
                        Expandable(text: about).padding(.top, 12)
                    }
                }
                .padding(.horizontal, 20)
                .padding(.top, 8)
                TrackList(tracks: album ? page.tracks.map { withCover($0, page) } : page.tracks, numbered: album, artists: !album, source: source)
                    .padding(.top, 10)
                if !page.header.meta.isEmpty {
                    Text(page.header.meta).font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading).padding(20)
                }
                ForEach(Array((page.more ?? []).music.enumerated()), id: \.offset) { ShelfView(shelf: $1).padding(.top, 14) }
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    let saved = library.has(id)
                    Button(saved ? "Remove from Library" : "Add to Library", systemImage: saved ? "checkmark" : "plus") {
                        library.toggle(MusicItem(kind: command, id: id, title: page.header.title, subtitle: page.header.subtitle, artists: page.header.artists,
                                                 thumbnail: page.header.thumbnail, wide: false, explicit: false))
                    }
                    .tint(.primary)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    if copying {
                        ProgressView().accessibilityLabel("Copying to YouTube Music")
                    } else {
                        Menu("More", systemImage: "ellipsis") {
                            Button("Play Next", systemImage: "text.line.first.and.arrowtriangle.forward") { player.enqueue(page.tracks, next: true) }
                            Button("Play Last", systemImage: "text.line.last.and.arrowtriangle.forward") { player.enqueue(page.tracks, next: false) }
                            if id.hasPrefix("spotify:") {
                                Button("Copy to YouTube Music", systemImage: "square.on.square") { copy(page) }
                            } else {
                                Button("Download", systemImage: "arrow.down.circle") {
                                    library.mobile.phone.download((album ? page.tracks.map { withCover($0, page) } : page.tracks).map(library.mobile.edited))
                                }
                            }
                        }
                        .tint(.primary)
                    }
                }
            }
        }
        .navigationBarTitleDisplayMode(.inline)
    }

    private struct Copied: Decodable {
        var copied: Int
        var total: Int
    }

    /// Makes the playlist on YouTube Music; a long one takes a minute, so the rest of Anora stays free.
    private func copy(_ page: ListPage) {
        copying = true
        Task {
            let phone = library.mobile.phone, name = page.header.title
            do {
                let done: Copied = try await Core.page(Command(cmd: "copy_playlist", tracks: page.tracks, name: name))
                phone.notice = Notice(title: "Playlist Copied", text: "\(done.copied) of \(done.total) songs are now in “\(name)” on YouTube Music.")
            } catch {
                phone.notice = Notice(title: "That Didn't Work", text: error.localizedDescription)
            }
            copying = false
        }
    }

    /// Album rows come without a cover of their own; the player needs one.
    private func withCover(_ track: Track, _ page: ListPage) -> Track {
        var track = track
        track.thumbnail = track.thumbnail ?? page.header.thumbnail
        return track
    }
}

/// Two lines of text that open up when tapped.
struct Expandable: View {
    var text: String
    var lines = 2
    @State private var open = false

    var body: some View {
        Button { withAnimation { open.toggle() } } label: {
            Text(text).font(.footnote).foregroundStyle(.secondary).lineLimit(open ? nil : lines).multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(.plain)
    }
}

struct ArtistView: View {
    var id: String
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    /// From the listener's chosen source; until that has answered, there is no picture yet.
    @State private var photo: String?
    @State private var looked = false

    private struct Art: Decodable { var heroUrl: String? }

    var body: some View {
        Loading { try await Core.page(Command(cmd: "artist", id: id)) as ArtistPage } content: { page in
            let shelves = page.shelves.music
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 28) {
                    hero(page)
                    if let latest = latest(shelves) { Latest(item: latest) }
                    if !page.topSongs.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            ShelfTitle(title: "Top Songs", route: page.topSongsSeeAll.map { Route.playlist($0.browseId) })
                            SongPages(title: page.name, tracks: page.topSongs)
                        }
                    }
                    ForEach(Array(shelves.enumerated()), id: \.offset) { if $1.layout != "circle" { ShelfView(shelf: $1) } }
                    VStack(alignment: .leading, spacing: 28) {
                        if let about = page.description, !about.isEmpty {
                            VStack(alignment: .leading, spacing: 8) {
                                ShelfTitle(title: "About \(page.name)")
                                Expandable(text: about, lines: 3).padding(.horizontal, 20)
                            }
                        }
                        ForEach(Array(shelves.enumerated()), id: \.offset) { _, shelf in
                            if shelf.layout == "circle" { ShelfView(shelf: Shelf(title: "Similar Artists", layout: "circle", items: shelf.items, seeAll: shelf.seeAll)) }
                        }
                    }
                    .padding(.vertical, 24)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color(.secondarySystemBackground))
                }
            }
            .ignoresSafeArea(edges: page.heroImage == nil ? [] : .top)
            .task {
                if !looked, library.mobile.choices.artistArt != "you-tube-music" {
                    let art: Art? = try? await Core.call(Command(cmd: "artist_art", name: page.name))
                    photo = art?.heroUrl
                }
                looked = true
            }
            .toolbar {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    let saved = library.has(page.id)
                    let toggle = {
                        library.toggle(MusicItem(kind: "artist", id: page.id, title: page.name, subtitle: "Artist", artists: [], thumbnail: page.heroImage, wide: false, explicit: false))
                    }
                    Button(saved ? "Remove from Library" : "Add to Library", systemImage: saved ? "star.fill" : "star", action: toggle)
                    Menu("More", systemImage: "ellipsis") {
                        ControlGroup {
                            Button(saved ? "Undo" : "Favourite", systemImage: saved ? "star.slash.fill" : "star.fill", action: toggle)
                            if !page.id.hasPrefix("navidrome:"), let link = URL(string: "https://music.youtube.com/channel/\(page.id)") {
                                ShareLink(item: link) { Label("Share", systemImage: "square.and.arrow.up.fill") }
                            }
                        }
                        if let song = page.topSongs.first {
                            Button("Create Station", systemImage: "badge.plus.radiowaves.right") { player.station(song) }
                        }
                    }
                }
            }
            .tint(.primary)
        }
        .navigationBarTitleDisplayMode(.inline)
    }

    /// The picture reaches the top of the screen and stretches when pulled down.
    @ViewBuilder private func hero(_ page: ArtistPage) -> some View {
        let name = HStack {
            Text(page.name).font(.largeTitle.bold()).lineLimit(2).minimumScaleFactor(0.7)
            Spacer()
            Button { player.play(page.topSongs, source: QueueSource(title: page.name, kind: "artist", id: page.id), shuffle: false) } label: {
                Image(systemName: "play.fill").font(.title3).foregroundStyle(.white).frame(width: 44, height: 44).background(.accent, in: .circle)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Play")
            .accessibilityIdentifier("play-all")
        }
        .padding(.horizontal, 20)
        if page.heroImage == nil {
            name
        } else {
            Picture(url: photo ?? (looked ? page.heroImage : nil), pixels: 1200)
                .aspectRatio(1, contentMode: .fit)
                .overlay { LinearGradient(colors: [.clear, .black.opacity(0.5)], startPoint: .center, endPoint: .bottom) }
                .visualEffect { picture, place in
                    let pulled = max(0, place.frame(in: .scrollView).minY)
                    return picture.scaleEffect(1 + pulled / max(1, place.size.height), anchor: .bottom)
                }
                .overlay(alignment: .bottom) { name.foregroundStyle(.white).padding(.bottom, 16) }
        }
    }

    /// The newest of the first album and the first single; YouTube lists each newest first.
    private func latest(_ shelves: [Shelf]) -> MusicItem? {
        shelves.filter { $0.layout == "square" }.compactMap(\.items.first).filter { $0.kind == "album" }
            .max { ($0.subtitle.suffix(4)) < ($1.subtitle.suffix(4)) }
    }
}

/// The newest release, on a row of its own.
private struct Latest: View {
    var item: MusicItem
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @Namespace private var place

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            if let route = item.route(from: place) {
                NavigationLink(value: route) { Artwork(url: item.thumbnail, size: 98, radius: 8).overlay { if player.isPlaying(item) { PlayingCover(radius: 8) } }.zoomSource(item, place, radius: 8) }.buttonStyle(.plain).accessibilityLabel(item.title)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text("LATEST RELEASE").font(.caption2.weight(.medium)).foregroundStyle(.secondary)
                HStack(spacing: 5) {
                    Text(item.title).font(.callout)
                    if item.explicit { ExplicitBadge() }
                }
                Text(item.subtitle).font(.footnote).foregroundStyle(.secondary)
                let saved = library.has(item.id)
                Button { library.toggle(item) } label: {
                    Image(systemName: saved ? "checkmark" : "plus").font(.footnote.bold()).foregroundStyle(.accent).frame(width: 30, height: 30).background(.quaternary, in: .circle)
                }
                .buttonStyle(.plain)
                .padding(.top, 4)
                .accessibilityLabel(saved ? "Remove from Library" : "Add to Library")
            }
            .lineLimit(1)
        }
        .padding(.horizontal, 20)
    }
}
