import Foundation

/// One command for the Rust side (crates/mobile/src/lib.rs `Command`).
struct Command: Encodable {
    var cmd: String
    var hl: String?
    var gl: String?
    var id: String?
    var params: String?
    var q: String?
    var track: Track?
    var tracks: [Track]?
    var start: Int?
    var source: QueueSource?
    var shuffle: Bool?
    var next: Bool?
    var on: Bool?
    var play: Bool?
    var index: Int?
    var from: Int?
    var to: Double?
    var settings: PlaybackOptions?
    var gain: Double?
    var sources: [String]?
    var preferSyllables: Bool?
    var account: String?
    var cookies: [LoginCookie]?
    var key: String?
    var secret: String?
    var options: Options?
    var name: String?
    var path: String?
    var token: String?
    var liked: Bool?
    var server: String?
    var user: String?
    var password: String?
    var address: String?
    var look: Bool?
}

struct CoreError: LocalizedError {
    var errorDescription: String?
}

/// What a command with nothing to say answers with.
struct Nothing: Decodable {
    init(from decoder: Decoder) throws {}
}

enum Core {
    /// Player commands run one after another; pages load side by side.
    static let player = DispatchQueue(label: "anora.player", qos: .userInitiated)
    static let pages = DispatchQueue(label: "anora.pages", qos: .userInitiated, attributes: .concurrent)

    private struct Answer<T: Decodable>: Decodable {
        var ok: T?
        var error: String?
    }

    /// `first` runs right before the command, on its queue.
    static func call<T: Decodable>(_ command: Command, on queue: DispatchQueue = pages, first: @escaping () throws -> Void = {}) async throws -> T? {
        try await withCheckedThrowingContinuation { done in
            queue.async {
                done.resume(with: Result {
                    try first()
                    return try run(command)
                })
            }
        }
    }

    /// A page that has to be there.
    static func page<T: Decodable>(_ command: Command) async throws -> T {
        guard let page: T = try await call(command) else { throw CoreError(errorDescription: "Nothing came back") }
        return page
    }

    private static func run<T: Decodable>(_ command: Command) throws -> T? {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let request = String(decoding: try encoder.encode(command), as: UTF8.self)
        guard let raw = anora_call(request) else { throw CoreError(errorDescription: "Anora didn't answer") }
        defer { anora_free(raw) }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let answer = try decoder.decode(Answer<T>.self, from: Data(bytes: raw, count: strlen(raw)))
        if let error = answer.error { throw CoreError(errorDescription: error) }
        return answer.ok
    }
}

// MARK: - The shared data types (crates/model, crates/state)

struct ArtistRef: Codable, Hashable {
    var name: String
    var id: String?
}

struct AlbumRef: Codable, Hashable {
    var name: String
    var id: String?
}

extension [ArtistRef] {
    var line: String { count == 1 ? self[0].name : map(\.name).formatted(.list(type: .and, width: .narrow)) }
}

struct Track: Codable, Hashable {
    var videoId: String
    var title: String
    var artists: [ArtistRef]
    var album: AlbumRef?
    var durationSec: Int?
    var explicit: Bool
    var thumbnail: String?
    var index: Int?
    var plays: String?
    var unavailable: String?
    var video: Bool?
    var localPath: String?

    var artistLine: String { artists.line }
    /// What its moving cover goes by: songs of one album share it.
    var filmAlbum: String? { album.map { (artists.first?.name ?? "") + "\n" + $0.name } }
    var playable: Bool { unavailable == nil || unavailable == "greyed" }
}

struct MusicItem: Codable, Hashable {
    var kind: String
    var id: String
    var title: String
    var subtitle: String
    var artists: [ArtistRef]
    var album: AlbumRef?
    var thumbnail: String?
    var wide: Bool
    var durationSec: Int?
    var explicit: Bool

    var isArtist: Bool { kind == "artist" }

    var track: Track? {
        guard kind == "song" || kind == "video" else { return nil }
        return Track(videoId: id, title: title, artists: artists, album: album, durationSec: durationSec,
                     explicit: explicit, thumbnail: thumbnail, video: kind == "video")
    }

    var route: Route? {
        switch kind {
        case "album": .album(id)
        case "playlist": .playlist(id)
        case "spotify-playlist": .playlist(id.hasPrefix("spotify:") ? id : "spotify:\(id)")
        case "artist": .artist(id)
        default: nil
        }
    }
}

struct BrowseLink: Codable, Hashable {
    var browseId: String
    var params: String?
}

struct Shelf: Codable, Hashable {
    var title: String
    var strapline: String?
    var layout: String
    var items: [MusicItem]
    var seeAll: BrowseLink?
}

extension [Shelf] {
    /// Without what Anora can't open, such as podcast episodes.
    var music: [Shelf] {
        compactMap { shelf in
            var shelf = shelf
            shelf.items.removeAll { $0.route == nil && $0.track == nil }
            return shelf.items.isEmpty ? nil : shelf
        }
    }
}

struct HeaderInfo: Codable, Hashable {
    var title: String
    var subtitle: String
    var meta: String
    var description: String?
    var thumbnail: String?
    var artists: [ArtistRef]
}

/// An album or a playlist: both are a header and songs.
struct ListPage: Codable {
    var id: String
    var header: HeaderInfo
    var tracks: [Track]
    var more: [Shelf]?
}

struct ArtistPage: Codable {
    var id: String
    var name: String
    var description: String?
    var heroImage: String?
    var topSongs: [Track]
    var topSongsSeeAll: BrowseLink?
    var shelves: [Shelf]
}

struct HomePage: Codable {
    var shelves: [Shelf]
}

struct BrowsePage: Codable {
    var title: String
    var shelves: [Shelf]
    var grid: [MusicItem]
    var tracks: [Track]
}

struct Category: Codable, Hashable {
    var title: String
    var color: UInt32
    var link: BrowseLink
}

struct CategoryGroup: Codable, Hashable {
    var title: String
    var categories: [Category]
}

struct SearchResults: Codable {
    var top: [MusicItem]
    var songs: [MusicItem]
    var artists: [MusicItem]
    var albums: [MusicItem]
    var playlists: [MusicItem]
    var videos: [MusicItem]
}

/// Where a queue came from; `kind` is one of `SourceType`'s names.
struct QueueSource: Codable, Hashable {
    var title: String
    var kind: String
    var id: String?
}

struct QueueEntry: Codable, Identifiable, Hashable {
    var entryId: String
    var track: Track
    var source: QueueSource?
    /// The song that was tapped, when another took its place.
    var picked: String?
    var id: String { entryId }
}

struct QueueList: Codable {
    var index: Int
    var entries: [QueueEntry]
}

struct PlayerState: Codable, Equatable {
    var status = "idle"
    var wantPlay = false
    var error: String?
    var entryId: String?
    var track: Track?
    var position = 0.0
    var duration: Double?
    var shuffle = false
    var `repeat` = "off"
    var autoplay = true
    var revision = 0
    /// Goes up when the songs on the phone change.
    var songs: Int?
    /// The computer this is the player of, if not the phone.
    var device: String?
    var volume: Double?
    var speed: Double?
    /// The music just came to the phone and waits for the app to start it.
    var resume: Bool?
}

struct LyricWord: Codable, Hashable {
    var start: Double
    var end: Double
    var text: String
}

/// What answers the line from behind, in brackets.
struct Adlib: Codable, Hashable {
    var text: String
    var words: [LyricWord]
}

struct LyricLine: Codable, Hashable {
    var start: Double
    var end: Double?
    var text: String
    var words: [LyricWord]
    var background: Adlib?
    var trailing: Bool
    /// The first line still lit while this one is sung: itself, unless singers overlap.
    var litFrom: Int
}

struct Lyrics: Codable {
    var label: String
    var synced: Bool
    var lines: [LyricLine]
}


/// The mobile subset of the shared playback settings. Missing fields use Rust defaults.
struct PlaybackOptions: Codable, Equatable {
    var volume: Double = 1
    var muted = false
    var speed: Double = 1
    var keepPitch = true
    var skipSilence = false
    var normalize = true
    var crossfadeSec: Double = 0
    var automix = false
    var automixBars = 16
    var equalizer = EqualizerOptions()
}

struct EqualizerOptions: Codable, Equatable {
    var enabled = false
    var bandsDb = Array(repeating: 0.0, count: 10)
    var preampDb: Double = 0
}
