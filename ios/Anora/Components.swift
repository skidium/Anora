import CoreImage.CIFilterBuiltins
import SwiftUI

// MARK: - Pictures

enum ImageLoader {
    private static let cache = NSCache<NSString, UIImage>()

    /// googleusercontent resizes on demand; it refuses bursts of odd sizes, so
    /// these are the ones YouTube Music asks for (youtube/artwork.rs).
    static func address(_ url: String, pixels: CGFloat) -> String {
        guard url.contains("googleusercontent.com") || url.contains("ggpht.com") else { return url }
        let size = [60, 120, 226, 544, 1200].first { CGFloat($0) >= pixels } ?? 1200
        var base = url
        if let cut = url.lastIndex(of: "="), !url[cut...].contains("/") { base = String(url[..<cut]) }
        // "p" crops to a square; without it an artist's wide picture comes back low.
        return "\(base)=w\(size)-h\(size)\(size == 1200 ? "-p" : "")-l90-rj"
    }

    static func cached(_ url: String, pixels: CGFloat) -> UIImage? {
        cache.object(forKey: address(url, pixels: pixels) as NSString)
    }

    /// A cover on the phone. An update of Anora moves its folder, so only what follows that is kept of the path.
    private static func file(_ address: String) -> URL {
        let path = String(address.dropFirst("file://".count))
        guard let app = path.range(of: "/Application/"), let rest = path[app.upperBound...].firstIndex(of: "/") else { return URL(fileURLWithPath: path) }
        return URL(fileURLWithPath: NSHomeDirectory() + path[rest...])
    }

    static func load(_ url: String, pixels: CGFloat) async -> UIImage? {
        if let image = cached(url, pixels: pixels) { return image }
        let address = address(url, pixels: pixels)
        var link = address.hasPrefix("file://") ? file(address) : URL(string: address)
        if address.hasPrefix("navidrome:") || address.hasPrefix("shared:") {
            guard let path: String = try? await Core.call(Command(cmd: "cover", address: address)) else { return nil }
            link = URL(fileURLWithPath: path)
        }
        guard let link, let (data, _) = try? await URLSession.shared.data(from: link),
              let image = await UIImage(data: data)?.byPreparingForDisplay() else { return nil }
        cache.setObject(image, forKey: address as NSString)
        return image
    }

    private static let painter = CIContext()

    /// A cover's colours without its shapes. Blurred once and kept, where a live blur is redone for every frame.
    static func blurred(_ url: String) async -> UIImage? {
        let key = "blurred \(url)" as NSString
        if let image = cache.object(forKey: key) { return image }
        guard let small = await load(url, pixels: 120), let input = CIImage(image: small) else { return nil }
        let blur = CIFilter.gaussianBlur()
        blur.inputImage = input.clampedToExtent()
        blur.radius = Float(min(input.extent.width, input.extent.height) * 0.1)
        let colour = CIFilter.colorControls()
        colour.inputImage = blur.outputImage
        colour.saturation = 1.3
        guard let output = colour.outputImage, let done = painter.createCGImage(output, from: input.extent) else { return nil }
        let image = UIImage(cgImage: done)
        cache.setObject(image, forKey: key)
        return image
    }
}

/// The blurred cover, for behind text.
struct BlurredPicture: View {
    var url: String?
    @State private var image: UIImage?

    var body: some View {
        Color.gray
            .overlay { if let image { Image(uiImage: image).resizable().scaledToFill() } }
            .clipped()
            .task(id: url) { if let url { image = await ImageLoader.blurred(url) } }
            .accessibilityHidden(true)
    }
}

/// A picture that fills whatever frame it is given.
struct Picture: View {
    var url: String?
    var pixels: CGFloat
    @State private var loaded: (url: String, image: UIImage)?

    var body: some View {
        Rectangle()
            .fill(.quaternary)
            .overlay {
                // The last picture stays until the new one is there.
                if let url, let image = (loaded?.url == url ? nil : ImageLoader.cached(url, pixels: pixels)) ?? loaded?.image {
                    Image(uiImage: image).resizable().scaledToFill()
                } else {
                    Image(systemName: "music.note").foregroundStyle(.tertiary)
                }
            }
            .clipped()
            .task(id: url) {
                guard let url else { return loaded = nil }
                let image = await ImageLoader.load(url, pixels: pixels)
                if !Task.isCancelled { loaded = image.map { (url, $0) } }
            }
            .accessibilityHidden(true)
    }
}

struct Artwork: View {
    var url: String?
    var size: CGFloat
    var radius: CGFloat = 8
    var wide = false
    var round = false
    @Environment(\.displayScale) private var scale

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: round ? size : radius, style: .continuous)
        Picture(url: url, pixels: size * scale)
            .frame(width: wide ? size * 16 / 9 : size, height: size)
            .clipShape(shape)
            .overlay(shape.strokeBorder(.primary.opacity(0.08), lineWidth: 0.5))
    }
}

// MARK: - Loading a page

/// Loads a page once, with a way to try again.
struct Loading<Value, Content: View>: View {
    var load: () async throws -> Value
    @ViewBuilder var content: (Value) -> Content
    @State private var value: Value?
    @State private var error: String?
    @State private var attempt = 0

    var body: some View {
        Group {
            if let value {
                content(value)
            } else if let error {
                ContentUnavailableView {
                    Label("Can't Load This", systemImage: "wifi.exclamationmark")
                } description: {
                    Text(error)
                } actions: {
                    Button("Try Again") {
                        self.error = nil
                        attempt += 1
                    }
                    .buttonStyle(.glass)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: attempt) {
            guard value == nil else { return }
            do { value = try await load() } catch { self.error = error.localizedDescription }
        }
    }
}

// MARK: - Songs and cards

struct TrackMenu: View {
    var track: Track
    var edit: (() -> Void)? = nil
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library

    var body: some View {
        let saved = library.has(track)
        ControlGroup {
            Button(saved ? "Remove" : "Add", systemImage: saved ? "minus.circle.fill" : "plus.circle.fill") { library.toggle(track) }
            if let link = track.link {
                ShareLink(item: link) { Label("Share", systemImage: "square.and.arrow.up.fill") }
            }
        }
        if let edit { Button("Edit Song Info", systemImage: "pencil", action: edit) }
        Button("Play Next", systemImage: "text.line.first.and.arrowtriangle.forward") { player.enqueue([track], next: true) }
        Button("Play Last", systemImage: "text.line.last.and.arrowtriangle.forward") { player.enqueue([track], next: false) }
        Button("Create Station", systemImage: "badge.plus.radiowaves.right") { player.station(track) }
        if let kept = library.mobile.phone.saved(track.videoId) {
            Button("Remove Download", systemImage: "trash", role: .destructive) { library.mobile.phone.delete(kept) }
        } else if track.onYouTube {
            Button("Download", systemImage: "arrow.down.circle") { library.mobile.phone.download([library.mobile.edited(track)]) }
        }
        if !library.mobile.playlists.isEmpty {
            Menu("Add to Anora Playlist", systemImage: "music.note.list") {
                ForEach(library.mobile.playlists) { list in
                    Button(list.name) { library.mobile.add(track, to: list.id) }
                }
            }
        }
        Menu("Lyrics Source", systemImage: "text.quote") {
            Button("Automatic") {
                library.mobile.lyricOverrides.removeValue(forKey: track.videoId)
                if player.track?.videoId == track.videoId { player.reloadLyrics() }
            }
            ForEach(MobileStore.lyricProviders, id: \.0) { source in
                Button(source.1) {
                    library.mobile.lyricOverrides[track.videoId] = source.0
                    if player.track?.videoId == track.videoId { player.reloadLyrics() }
                }
            }
        }
        Divider()
        GoTo(ways: Way.from(track))
    }
}

/// Where a song leads: the playlist it was started from, its album and its artist.
struct Way {
    var title: String
    var symbol: String
    var detail: String?
    /// Nowhere itself when it holds several `ways`.
    var route: Route?
    var ways: [Way] = []

    static func from(_ track: Track, source: QueueSource? = nil) -> [Way] {
        var ways: [Way] = []
        // Pages of YouTube's own ("FE…") call themselves playlists too.
        if let source, source.kind == "playlist", let id = source.id, !id.hasPrefix("FE") {
            ways.append(Way(title: "Go to Playlist", symbol: "music.note.list", detail: source.title, route: .playlist(id)))
        }
        let from = source?.kind == "album" ? source : nil
        if let id = track.album?.id ?? from?.id {
            ways.append(Way(title: "Go to Album", symbol: "square.stack", detail: track.album?.name ?? from?.title, route: .album(id)))
        }
        func route(_ artist: ArtistRef) -> Route { .artist(artist.id ?? "name:\(artist.name)") }
        if track.artists.count == 1, let artist = track.artists.first {
            ways.append(Way(title: "Go to Artist", symbol: "music.microphone", detail: artist.name, route: route(artist)))
        } else if !track.artists.isEmpty {
            ways.append(Way(title: "Go to Artist", symbol: "music.microphone", detail: track.artistLine,
                            ways: track.artists.map { Way(title: $0.name, symbol: "music.microphone", route: route($0)) }))
        }
        return ways
    }
}

/// `Way`s as the entries of a menu.
struct GoTo: View {
    var ways: [Way]
    @Environment(Router.self) private var router

    var body: some View {
        ForEach(Array(ways.enumerated()), id: \.offset) { _, way in
            if let route = way.route {
                Button { router.open(route) } label: { label(way) }
            } else {
                Menu {
                    ForEach(Array(way.ways.enumerated()), id: \.offset) { _, inner in
                        Button { if let route = inner.route { router.open(route) } } label: { label(inner) }
                    }
                } label: { label(way) }
            }
        }
    }

    @ViewBuilder private func label(_ way: Way) -> some View {
        Label(way.title, systemImage: way.symbol)
        if let detail = way.detail { Text(detail) }
    }
}

struct ExplicitBadge: View {
    var font = Font.caption2

    var body: some View {
        Image(systemName: "e.square.fill").font(font).foregroundStyle(.secondary).accessibilityLabel("Explicit")
    }
}

/// A song in a list: its number on an album, its cover everywhere else.
struct TrackRow: View {
    var track: Track
    var number: Int?
    /// On an album page the artist is already at the top.
    var showArtist = true
    var play: () -> Void
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var editing: TrackEditRequest?

    var body: some View {
        let track = library.mobile.edited(self.track)
        let current = player.isCurrent(track.videoId)
        HStack(spacing: 12) {
            Button(action: play) {
                HStack(spacing: 12) {
                    if let number {
                        Group {
                            if current { PlayingBars(moving: player.playing) } else { Text("\(number)").foregroundStyle(.secondary) }
                        }
                        .frame(width: 26)
                    } else {
                        Artwork(url: track.thumbnail, size: 48, radius: 6)
                            .overlay { if current { PlayingCover(radius: 6) } }
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 5) {
                            Text(track.title)
                            if track.explicit { ExplicitBadge() }
                        }
                        if showArtist, !track.artistLine.isEmpty {
                            Text(track.artistLine).font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                    .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(!track.playable)
            .opacity(track.playable ? 1 : 0.4)
            Menu { TrackMenu(track: track, edit: { editing = TrackEditRequest(track: track) }) } label: {
                Image(systemName: "ellipsis").frame(width: 32, height: 40).contentShape(.rect)
            }
            .tint(.primary)
            .accessibilityLabel("More")
        }
        .padding(.vertical, 6)
        .contextMenu { TrackMenu(track: track, edit: { editing = TrackEditRequest(track: track) }) }
        .sheet(item: $editing) { request in EditTrackView(track: request.track) }
        .accessibilityIdentifier("track")
    }
}

/// Five bars that follow the playing sound, low to high, and shrink to dots when it stops, as in Apple Music.
private struct PlayingBars: View {
    var moving: Bool
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        TimelineView(.animation(paused: !moving || still)) { _ in
            let levels = heard
            HStack(spacing: 1.1) {
                ForEach(0..<5, id: \.self) { bar in
                    Capsule()
                        .frame(width: 2.33, height: moving ? 2.33 + 10.4 * CGFloat(levels[bar]) : 2.33)
                        .animation(.easeOut(duration: 0.12), value: moving)
                }
            }
        }
        .frame(height: 13)
        .accessibilityElement()
        .accessibilityLabel("Playing")
    }

    // shortcut: over Bluetooth the bars run ahead by its delay, until they wait for the session's output latency.
    private var heard: [Float] {
        var levels = [Float](repeating: 0.5, count: 5)
        if !still { anora_levels(&levels) }
        return levels
    }
}

/// The bars over the cover of what's playing.
struct PlayingCover: View {
    var radius: CGFloat
    @Environment(Player.self) private var player

    var body: some View {
        PlayingBars(moving: player.playing)
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(.black.opacity(0.5), in: .rect(cornerRadius: radius, style: .continuous))
    }
}

/// Song rows with Apple Music's inset dividers.
struct TrackList: View {
    var tracks: [Track]
    var numbered = false
    var artists = true
    var source: QueueSource
    @Environment(Player.self) private var player

    var body: some View {
        LazyVStack(spacing: 0) {
            ForEach(Array(tracks.enumerated()), id: \.offset) { i, track in
                TrackRow(track: track, number: numbered ? i + 1 : nil, showArtist: artists) {
                    player.play(tracks, from: i, source: source, shuffle: false)
                }
                if i < tracks.count - 1 { Divider().padding(.leading, numbered ? 38 : 60) }
            }
        }
        .padding(.horizontal, 20)
    }
}

/// An album, playlist, artist or song as a cover with two lines under it.
struct ItemCard: View {
    var item: MusicItem
    var size: CGFloat = 160
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @Namespace private var place

    var body: some View {
        Group {
            if let route = item.route(from: place) {
                NavigationLink(value: route) { card }
            } else {
                Button { if let track = item.track { player.play(track, source: .home) } } label: { card }
            }
        }
        .buttonStyle(.plain)
        .contextMenu {
            if let track = item.track {
                TrackMenu(track: track)
            } else {
                let saved = library.has(item.id)
                Button(saved ? "Remove from Library" : "Add to Library", systemImage: saved ? "minus.circle" : "plus") { library.toggle(item) }
            }
        }
        .accessibilityIdentifier("card-\(item.kind)")
    }

    private var card: some View {
        VStack(alignment: item.isArtist ? .center : .leading, spacing: 2) {
            Artwork(url: item.thumbnail, size: size, wide: item.wide, round: item.isArtist)
                .overlay { if player.isPlaying(item) { PlayingCover(radius: item.isArtist ? size / 2 : 8) } }
                .zoomSource(item, place, radius: 8).padding(.bottom, 4)
            HStack(spacing: 4) {
                Text(item.title)
                if item.explicit { ExplicitBadge() }
            }
            if !item.isArtist { Text(item.line).foregroundStyle(.secondary) }
        }
        .font(.footnote)
        .lineLimit(1)
        .frame(width: item.wide ? size * 16 / 9 : size)
        .contentShape(.rect)
    }
}

extension MusicItem {
    /// The artist where one is known, else the second line without its "Album • ".
    var line: String {
        if !artists.isEmpty { return artists.line }
        let parts = subtitle.components(separatedBy: " • ")
        return parts.count > 1 ? parts.dropFirst().joined(separator: " • ") : subtitle
    }
}

extension QueueSource {
    static let home = QueueSource(title: "Home", kind: "home")
    static let search = QueueSource(title: "Search", kind: "search")
    static let library = QueueSource(title: "Library", kind: "library")
}

/// A shelf's heading, with the chevron when it leads somewhere.
struct ShelfTitle: View {
    var title: String
    var strapline: String?
    var route: Route?

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            if let strapline { Text(strapline.capitalized).font(.footnote).foregroundStyle(.secondary) }
            if let route {
                NavigationLink(value: route) {
                    HStack(spacing: 5) {
                        Text(title)
                        Image(systemName: "chevron.right").font(.footnote.bold()).foregroundStyle(.secondary)
                    }
                }
                .buttonStyle(.plain)
            } else {
                Text(title)
            }
        }
        .font(.title2.bold())
        .lineLimit(1)
        .padding(.horizontal, 20)
        .accessibilityAddTraits(.isHeader)
    }
}

struct ShelfView: View {
    var shelf: Shelf

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ShelfTitle(title: shelf.title, strapline: shelf.strapline, route: route)
            if shelf.layout == "tracks" {
                SongPages(title: shelf.title, tracks: shelf.items.compactMap(\.track))
            } else {
                ScrollView(.horizontal) {
                    LazyHStack(alignment: .top, spacing: 14) {
                        ForEach(Array(shelf.items.enumerated()), id: \.offset) { ItemCard(item: $1, size: shelf.layout == "video" ? 130 : shelf.layout == "circle" ? 126 : 160) }
                    }
                    .scrollTargetLayout()
                }
                .shelfScrolling()
            }
        }
    }

    private var route: Route? {
        if let all = shelf.seeAll { return .browse(shelf.title, all) }
        return shelf.layout == "tracks" ? nil : .items(shelf.title, shelf.items)
    }
}

/// Four songs to a column, columns side by side.
struct SongPages: View {
    var title: String
    var tracks: [Track]
    @Environment(Player.self) private var player

    var body: some View {
        ScrollView(.horizontal) {
            LazyHGrid(rows: Array(repeating: GridItem(.fixed(60), spacing: 0), count: min(4, max(1, tracks.count))), spacing: 14) {
                ForEach(Array(tracks.enumerated()), id: \.offset) { i, track in
                    TrackRow(track: track) { player.play(tracks, from: i, source: QueueSource(title: title, kind: "home"), shuffle: false) }
                        .containerRelativeFrame(.horizontal) { width, _ in max(0, width - 14) }
                        .overlay(alignment: .bottom) { if i % 4 != 3 { Divider().padding(.leading, 60) } }
                }
            }
            .scrollTargetLayout()
        }
        .shelfScrolling()
    }
}

extension MusicItem {
    /// Albums and playlists open out of their cover (`zoomSource`).
    func route(from place: Namespace.ID) -> Route? { route.map { isArtist ? $0 : .zoom($0, id, place) } }
}

extension View {
    func zoomSource(_ item: MusicItem, _ place: Namespace.ID, radius: CGFloat) -> some View {
        matchedTransitionSource(id: item.id, in: place) { $0.clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous)) }
    }

    func shelfScrolling() -> some View {
        scrollIndicators(.hidden).scrollTargetBehavior(.viewAligned).contentMargins(.horizontal, 20, for: .scrollContent)
    }
}

struct ItemGrid: View {
    var title: String
    var items: [MusicItem]

    var body: some View {
        ScrollView { ItemGridContent(items: items).padding(.vertical, 12) }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// Two covers to a row.
struct ItemGridContent: View {
    var items: [MusicItem]
    @State private var width: CGFloat = 0

    var body: some View {
        // Two columns, 20 at the sides and 16 between.
        let size = max(120, (width - 56) / 2)
        LazyVGrid(columns: [GridItem(spacing: 16), GridItem()], spacing: 18) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                ItemCard(item: item, size: item.wide ? size * 9 / 16 : size)
            }
        }
        .padding(.horizontal, 20)
        .frame(maxWidth: .infinity)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }
}
