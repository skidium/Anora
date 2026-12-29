import AppIntents
import MediaIntents

// What Siri and the Shortcuts app can ask for. Plain "pause", "next" and the like
// come through the lock screen's controls instead (Player.observeSystem).

struct SiriError: Error, CustomLocalizedStringResourceConvertible {
    var localizedStringResource: LocalizedStringResource
}

@MainActor
private enum Siri {
    static var player: Player { Shared.player }
    static var library: Library { Shared.library }

    /// The app may only just have been started for this.
    static func ready(playing: Bool = false) async throws {
        await library.mobile.start()
        await player.refresh()
        if playing, player.track == nil { throw SiriError(localizedStringResource: "Nothing is playing in Anora.") }
    }

    /// Stays until the music runs: iOS may put the app to sleep once a request is done.
    static func start(_ run: () -> Void) async throws {
        player.problem = nil
        run()
        for _ in 0..<80 {
            try await Task.sleep(for: .milliseconds(100))
            if let problem = player.problem {
                player.problem = nil
                throw SiriError(localizedStringResource: "\(problem)")
            }
            if player.state.status == "playing" { return }
        }
    }

    /// The best match, so Siri has nothing to ask about: a list of the listener's own by its name, else the search's.
    static func find(_ query: String) async throws -> MusicItem? {
        func bare(_ name: String) -> [String] {
            name.lowercased().split { !$0.isLetter && !$0.isNumber }.map(String.init).filter { !["my", "the", "playlist", "album"].contains($0) }
        }
        let wanted = bare(query)
        let own = library.mobile.playlists.map {
            MusicItem(kind: "playlist", id: $0.id.uuidString, title: $0.name, subtitle: "", artists: [], wide: false, explicit: false)
        }
        if !wanted.isEmpty, let item = (own + library.items).first(where: { bare($0.title) == wanted }) { return item }
        let found: SearchResults = try await Core.page(Command(cmd: "search", q: query))
        let top = found.top.first { $0.track != nil || $0.route != nil }
        // The song sounds better than its video.
        return top?.kind == "video" ? found.songs.first ?? top : top ?? found.songs.first
    }

    static func matches(_ query: String, kind: String) async throws -> [MusicItem] {
        try await ready()
        let best = try await find(query)
        if let best, best.kind == kind { return [best] }
        let found: SearchResults = try await Core.page(Command(cmd: "search", q: query))
        switch kind {
        case "album": return found.albums
        case "artist": return found.artists
        case "playlist": return found.playlists
        default: return found.songs
        }
    }

    static func tracks(of item: MusicItem) async throws -> [Track] {
        if let track = item.track { return [track] }
        if let own = library.mobile.playlists.first(where: { $0.id.uuidString == item.id }) { return own.tracks }
        if item.isArtist {
            let page: ArtistPage = try await Core.page(Command(cmd: "artist", id: item.id))
            return page.topSongs
        }
        let page: ListPage = try await Core.page(Command(cmd: item.kind, id: item.id))
        return page.tracks.map { track in
            var track = track
            track.thumbnail = track.thumbnail ?? page.header.thumbnail
            return track
        }
    }

    static func play(_ item: MusicItem, shuffle: Bool = false) async throws {
        if let track = item.track { return try await start { player.play(track, source: .search) } }
        let tracks = try await tracks(of: item)
        guard tracks.contains(where: \.playable) else { throw SiriError(localizedStringResource: "There are no songs to play in \(item.title).") }
        let source = QueueSource(title: item.title, kind: item.kind, id: item.id)
        try await start { shuffle ? player.shuffle(tracks, source: source) : player.play(tracks, source: source, shuffle: false) }
    }
}

// MARK: - Requests

struct PlaySongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play a Song"
    static let description = IntentDescription("Finds a song, album, artist or playlist and plays it.")
    @Parameter(title: "Song", requestValueDialog: "Which song?") var song: String

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready()
        guard let item = try await Siri.find(song) else { throw SiriError(localizedStringResource: "Anora couldn't find \(song).") }
        try await Siri.play(item)
        return .result()
    }
}

struct ShuffleFavouritesIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Shuffle Favourites"

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready()
        let songs = Siri.library.songs
        guard !songs.isEmpty else { throw SiriError(localizedStringResource: "You have no favourite songs in Anora yet.") }
        try await Siri.start { Siri.player.shuffle(songs, source: .library) }
        return .result()
    }
}

enum SkipLength: Int, AppEnum {
    case ten = 10, fifteen = 15, thirty = 30, sixty = 60
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Seconds"
    static let caseDisplayRepresentations: [Self: DisplayRepresentation] = [
        .ten: "10 seconds", .fifteen: "15 seconds", .thirty: "30 seconds", .sixty: "60 seconds",
    ]
}

struct SkipForwardIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Skip Forward"
    @Parameter(title: "Length", default: .ten) var length: SkipLength

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        Siri.player.skip(Double(length.rawValue))
        return .result()
    }
}

struct RewindIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Rewind"
    @Parameter(title: "Length", default: .ten) var length: SkipLength

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        Siri.player.skip(-Double(length.rawValue))
        return .result()
    }
}

/// The widgets' play button.
struct PlayPauseIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play or Pause"

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready()
        if Siri.player.track == nil {
            guard let last = Siri.library.recent.first else { throw SiriError(localizedStringResource: "Nothing is playing in Anora.") }
            try await Siri.start { Siri.player.play(last, source: .library) }
        } else if Siri.player.playing { Siri.player.pause() } else { try await Siri.start { Siri.player.resume() } }
        return .result()
    }
}

/// A cover on the Recently Played widget.
struct PlayRecentIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play a Recent Song"
    static let isDiscoverable = false
    @Parameter(title: "Song") var id: String

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready()
        guard let track = Siri.library.recent.first(where: { $0.videoId == id }) else { throw SiriError(localizedStringResource: "That song is no longer in Recently Played.") }
        try await Siri.start { Siri.player.play(track, source: .library) }
        return .result()
    }
}

struct NextSongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Next Song"

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        try await Siri.start { Siri.player.next() }
        return .result()
    }
}

struct PreviousSongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Previous Song"

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        try await Siri.start { Siri.player.back() }
        return .result()
    }
}

enum OnOff: String, AppEnum {
    case on, off
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "On or Off"
    static let caseDisplayRepresentations: [Self: DisplayRepresentation] = [.on: "on", .off: "off"]
}

struct ShuffleIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Turn Shuffle On or Off"
    @Parameter(title: "Shuffle", default: .on) var to: OnOff

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        Siri.player.setShuffle(to == .on)
        return .result()
    }
}

enum RepeatWhat: String, AppEnum {
    case one, all, off
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Repeat"
    static let caseDisplayRepresentations: [Self: DisplayRepresentation] = [.one: "this song", .all: "all songs", .off: "off"]
}

struct RepeatIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Repeat"
    @Parameter(title: "Repeat", default: .one) var what: RepeatWhat

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        Siri.player.setRepeat(what.rawValue)
        return .result()
    }
}

struct FavouriteIntent: AppIntent {
    static let title: LocalizedStringResource = "Favourite This Song"

    @MainActor func perform() async throws -> some IntentResult & ProvidesDialog {
        try await Siri.ready(playing: true)
        guard let track = Siri.player.track else { throw SiriError(localizedStringResource: "Nothing is playing in Anora.") }
        if !Siri.library.has(track) { Siri.library.toggle(track) }
        Siri.player.showStar()
        return .result(dialog: "\(track.title) is in your favourites.")
    }
}

struct StationIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play More Like This"

    @MainActor func perform() async throws -> some IntentResult {
        try await Siri.ready(playing: true)
        if let track = Siri.player.track { try await Siri.start { Siri.player.station(track) } }
        return .result()
    }
}

/// Apple allows ten, and each phrase has to name the app.
struct AnoraShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: PlaySongIntent(), phrases: [
            "Play a song in \(.applicationName)", "Play a song on \(.applicationName)", "Play something in \(.applicationName)", "Search \(.applicationName)",
        ], shortTitle: "Play a Song", systemImageName: "play.fill")
        AppShortcut(intent: ShuffleFavouritesIntent(), phrases: [
            "Shuffle my favourites in \(.applicationName)", "Shuffle my favorites in \(.applicationName)", "Shuffle my songs in \(.applicationName)",
            "Shuffle my music in \(.applicationName)", "Shuffle \(.applicationName)", "Play my favourites in \(.applicationName)", "Play my favorites in \(.applicationName)",
        ], shortTitle: "Shuffle Favourites", systemImageName: "star.fill")
        AppShortcut(intent: SkipForwardIntent(), phrases: [
            "Skip \(\.$length) in \(.applicationName)", "Skip forward \(\.$length) in \(.applicationName)", "Skip ahead \(\.$length) in \(.applicationName)",
            "Skip ahead in \(.applicationName)",
        ], shortTitle: "Skip Forward", systemImageName: "goforward.10")
        AppShortcut(intent: RewindIntent(), phrases: [
            "Rewind \(\.$length) in \(.applicationName)", "Go back \(\.$length) in \(.applicationName)", "Skip back \(\.$length) in \(.applicationName)",
            "Rewind \(.applicationName)",
        ], shortTitle: "Rewind", systemImageName: "gobackward.10")
        AppShortcut(intent: NextSongIntent(), phrases: [
            "Next song in \(.applicationName)", "Skip this song in \(.applicationName)", "Skip the song in \(.applicationName)",
        ], shortTitle: "Next Song", systemImageName: "forward.fill")
        AppShortcut(intent: PreviousSongIntent(), phrases: [
            "Previous song in \(.applicationName)", "Last song in \(.applicationName)", "Go back a song in \(.applicationName)",
        ], shortTitle: "Previous Song", systemImageName: "backward.fill")
        AppShortcut(intent: ShuffleIntent(), phrases: [
            "Turn \(\.$to) shuffle in \(.applicationName)", "Turn shuffle \(\.$to) in \(.applicationName)", "Shuffle \(\.$to) in \(.applicationName)",
        ], shortTitle: "Shuffle", systemImageName: "shuffle")
        AppShortcut(intent: RepeatIntent(), phrases: [
            "Repeat \(\.$what) in \(.applicationName)", "Turn repeat \(\.$what) in \(.applicationName)",
        ], shortTitle: "Repeat", systemImageName: "repeat")
        AppShortcut(intent: FavouriteIntent(), phrases: [
            "Like this song in \(.applicationName)", "Favourite this song in \(.applicationName)", "Favorite this song in \(.applicationName)",
        ], shortTitle: "Favourite Song", systemImageName: "star")
        AppShortcut(intent: StationIntent(), phrases: [
            "Play more like this in \(.applicationName)", "Start a station in \(.applicationName)",
        ], shortTitle: "More Like This", systemImageName: "dot.radiowaves.left.and.right")
    }
}

// MARK: - "Play Rather Lie by Playboi Carti", in one sentence (iOS 27)

private extension MusicItem {
    /// The whole item, so Siri's later question about it needs no search and no list kept.
    var siriID: String { (try? JSONEncoder().encode(self)).map { String(decoding: $0, as: UTF8.self) } ?? id }
    init?(siriID: String) {
        guard let item = try? JSONDecoder().decode(MusicItem.self, from: Data(siriID.utf8)) else { return nil }
        self = item
    }
    var shown: DisplayRepresentation { DisplayRepresentation(title: "\(title)", subtitle: "\(line)") }
}

@available(iOS 27.0, *)
@AppEntity(schema: .audio.artist)
struct ArtistEntity {
    static let defaultQuery = ArtistEntityQuery()
    let id: String
    var name: String
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }

    init(_ item: MusicItem) {
        id = item.siriID
        name = item.title
    }

    struct ArtistEntityQuery: EntityStringQuery {
        func entities(matching string: String) async throws -> [ArtistEntity] { try await Siri.matches(string, kind: "artist").map { ArtistEntity($0) } }
        func entities(for identifiers: [String]) async throws -> [ArtistEntity] { identifiers.compactMap { MusicItem(siriID: $0) }.map { ArtistEntity($0) } }
    }
}

@available(iOS 27.0, *)
@AppEntity(schema: .audio.album)
struct AlbumEntity {
    static let defaultQuery = AlbumEntityQuery()
    let id: String
    var title: String
    var artistName: String
    var artists: [ArtistEntity]
    var universalProductCode: String?
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(title)", subtitle: "\(artistName)") }

    init(_ item: MusicItem) {
        id = item.siriID
        title = item.title
        artistName = item.line
        artists = []
        universalProductCode = nil
    }

    struct AlbumEntityQuery: EntityStringQuery {
        func entities(matching string: String) async throws -> [AlbumEntity] { try await Siri.matches(string, kind: "album").map { AlbumEntity($0) } }
        func entities(for identifiers: [String]) async throws -> [AlbumEntity] { identifiers.compactMap { MusicItem(siriID: $0) }.map { AlbumEntity($0) } }
    }
}

@available(iOS 27.0, *)
@AppEntity(schema: .audio.song)
struct SongEntity {
    static let defaultQuery = SongEntityQuery()
    let id: String
    var title: String
    var artistName: String
    var composerName: String?
    var albumTitle: String?
    var artists: [ArtistEntity]
    var album: AlbumEntity?
    var composers: [ArtistEntity]
    var internationalStandardRecordingCode: String?
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(title)", subtitle: "\(artistName)") }

    init(_ item: MusicItem) {
        id = item.siriID
        title = item.title
        artistName = item.line
        composerName = nil
        albumTitle = item.album?.name
        artists = []
        album = nil
        composers = []
        internationalStandardRecordingCode = nil
    }

    struct SongEntityQuery: EntityStringQuery {
        func entities(matching string: String) async throws -> [SongEntity] { try await Siri.matches(string, kind: "song").map { SongEntity($0) } }
        func entities(for identifiers: [String]) async throws -> [SongEntity] { identifiers.compactMap { MusicItem(siriID: $0) }.map { SongEntity($0) } }
    }
}

@available(iOS 27.0, *)
@UnionValue
enum PlaylistOwner {
    case person(IntentPerson)
    case name(String)
}

@available(iOS 27.0, *)
@AppEntity(schema: .audio.playlist)
struct PlaylistEntity {
    static let defaultQuery = PlaylistEntityQuery()
    let id: String
    var title: String
    var owner: PlaylistOwner?
    var createdByMe: Bool?
    var curatedForMe: Bool?
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(title)") }

    init(_ item: MusicItem) {
        id = item.siriID
        title = item.title
        owner = nil
        createdByMe = nil
        curatedForMe = nil
    }

    struct PlaylistEntityQuery: EntityStringQuery {
        func entities(matching string: String) async throws -> [PlaylistEntity] { try await Siri.matches(string, kind: "playlist").map { PlaylistEntity($0) } }
        func entities(for identifiers: [String]) async throws -> [PlaylistEntity] { identifiers.compactMap { MusicItem(siriID: $0) }.map { PlaylistEntity($0) } }
    }
}

/// Apple's rules ask for it; Anora has nothing to warm up.
@available(iOS 27.0, *)
@AppEntity(schema: .audio.warmupAudioQueueResult)
struct WarmupResult {
    static let defaultQuery = WarmupResultQuery()
    let id: String
    var displayRepresentation: DisplayRepresentation { "Queue" }

    struct WarmupResultQuery: EntityStringQuery {
        func entities(matching string: String) async throws -> [WarmupResult] { [] }
        func entities(for identifiers: [String]) async throws -> [WarmupResult] { [] }
    }
}

@available(iOS 27.0, *)
@AppEnum(schema: .audio.playbackAttributes)
enum PlaybackAttributes: String {
    case shuffle
    case `repeat`
    static let caseDisplayRepresentations: [Self: DisplayRepresentation] = [.shuffle: "Shuffle", .repeat: "Repeat"]
}

@available(iOS 27.0, *)
@AppEnum(schema: .audio.queueInsertionLocation)
enum QueueInsertionLocation: String {
    case next
    case tail
    static let caseDisplayRepresentations: [Self: DisplayRepresentation] = [.next: "Play Next", .tail: "Play Last"]
}

@available(iOS 27.0, *)
@UnionValue
enum AudioItem {
    case song(SongEntity)
    case album(AlbumEntity)
    case artist(ArtistEntity)
    case playlist(PlaylistEntity)

    init(_ item: MusicItem) {
        switch item.kind {
        case "album": self = .album(AlbumEntity(item))
        case "artist": self = .artist(ArtistEntity(item))
        case "playlist": self = .playlist(PlaylistEntity(item))
        default: self = .song(SongEntity(item))
        }
    }

    fileprivate var item: MusicItem? {
        switch self {
        case .song(let song): MusicItem(siriID: song.id)
        case .album(let album): MusicItem(siriID: album.id)
        case .artist(let artist): MusicItem(siriID: artist.id)
        case .playlist(let playlist): MusicItem(siriID: playlist.id)
        }
    }
}

@available(iOS 27.0, *)
struct AudioItemQuery: IntentValueQuery {
    @MainActor func values(for input: AudioSearch) async throws -> [AudioItem] {
        try await Siri.ready()
        switch input.criteria {
        case .searchQuery(let query):
            return try await Siri.find(query).map { [AudioItem($0)] } ?? []
        case .unspecified:
            // "Play some music"
            guard let track = (Siri.library.songs.filter(\.onYouTube).randomElement() ?? Siri.library.recent.first(where: \.onYouTube)) else { return [] }
            return [AudioItem(MusicItem(kind: "song", id: track.videoId, title: track.title, subtitle: "", artists: track.artists, album: track.album,
                                        thumbnail: track.thumbnail, wide: false, durationSec: track.durationSec, explicit: track.explicit))]
        default:
            return []
        }
    }
}

@available(iOS 27.0, *)
@AppIntent(schema: .audio.playAudio)
struct PlayAudioIntent: AudioPlaybackIntent {
    var audioEntity: AudioItem
    var playbackAttributes: Set<PlaybackAttributes>
    var warmupAudioQueueResult: WarmupResult?
    var queueLocation: QueueInsertionLocation?

    @MainActor func perform() async throws -> some IntentResult {
        guard let item = audioEntity.item else { throw SiriError(localizedStringResource: "Anora couldn't find that.") }
        try await Siri.ready()
        if let queueLocation {
            let tracks = try await Siri.tracks(of: item)
            let add = { Siri.player.enqueue(tracks, next: queueLocation == .next) }
            // Into an empty player, the first song starts at once.
            if Siri.player.track == nil { try await Siri.start(add) } else { add() }
        } else {
            try await Siri.play(item, shuffle: playbackAttributes.contains(.shuffle))
            if playbackAttributes.contains(.repeat) { Siri.player.setRepeat(item.track == nil ? "all" : "one") }
        }
        return .result()
    }
}
