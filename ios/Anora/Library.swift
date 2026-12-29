import Foundation

/// What the listener saved and played, kept in one file on the phone.
@MainActor @Observable
final class Library {
    let mobile = MobileStore()

    private struct Saved: Codable {
        var songs: [Track] = []
        var items: [MusicItem] = []
        var recent: [Track] = []
    }

    private(set) var songs: [Track] { didSet { save() } }
    /// Newest first.
    private(set) var items: [MusicItem] { didSet { save() } }
    private(set) var recent: [Track] { didSet { save() } }

    private static let file = URL.applicationSupportDirectory.appending(path: "library.json")
    /// One write after another, away from the screen's thread.
    private static let disk = DispatchQueue(label: "anora.library", qos: .utility)

    init() {
        let saved = Self.read()
        songs = saved.songs
        items = saved.items
        recent = saved.recent
    }

    private static func read() -> Saved {
        guard let data = try? Data(contentsOf: file) else { return Saved() }
        do {
            return try JSONDecoder().decode(Saved.self, from: data)
        } catch {
            // Never write over a library that can't be read: set it aside.
            try? FileManager.default.moveItem(at: file, to: file.appendingPathExtension("\(Int(Date.now.timeIntervalSince1970)).bad"))
            return Saved()
        }
    }

    func items(_ kind: String) -> [MusicItem] { items.filter { $0.kind == kind } }

    func has(_ track: Track) -> Bool { songs.contains { $0.videoId == track.videoId } }
    func has(_ id: String) -> Bool { items.contains { $0.id == id } }

    func toggle(_ track: Track) {
        if has(track) {
            songs.removeAll { $0.videoId == track.videoId }
        } else {
            songs.insert(track, at: 0)
        }
        if mobile.choices.favouritesOnYoutube, track.onYouTube {
            // False when signed out: the star then stays on this phone.
            Task { let _: Bool? = try? await Core.call(Command(cmd: "like", id: track.videoId, liked: has(track))) }
        }
    }

    func toggle(_ item: MusicItem) {
        if has(item.id) {
            items.removeAll { $0.id == item.id }
        } else {
            items.insert(item, at: 0)
        }
    }

    func played(_ track: Track) {
        guard !mobile.privateSession else { return }
        mobile.record(track)
        recent = Array(([track] + recent.filter { $0.videoId != track.videoId }).prefix(50))
        WidgetFeed.update()
    }

    private func save() {
        let saved = Saved(songs: songs, items: items, recent: recent), file = Self.file
        Self.disk.async {
            do {
                try FileManager.default.createDirectory(at: .applicationSupportDirectory, withIntermediateDirectories: true)
                try JSONEncoder().encode(saved).write(to: file, options: .atomic)
            } catch {
                NSLog("library not saved: \(error)")
            }
        }
    }
}
