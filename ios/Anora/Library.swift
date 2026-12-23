import Foundation

/// What the listener saved and played, kept in one file on the phone.
@MainActor @Observable
final class Library {
    private struct Saved: Codable {
        var songs: [Track] = []
        var items: [MusicItem] = []
        var recent: [Track] = []
    }

    private var saved: Saved { didSet { save() } }

    private static let file = URL.applicationSupportDirectory.appending(path: "library.json")

    init() {
        guard let data = try? Data(contentsOf: Self.file) else {
            saved = Saved()
            return
        }
        do {
            saved = try JSONDecoder().decode(Saved.self, from: data)
        } catch {
            // Never write over a library that can't be read: set it aside.
            try? FileManager.default.moveItem(at: Self.file, to: Self.file.appendingPathExtension("\(Int(Date.now.timeIntervalSince1970)).bad"))
            saved = Saved()
        }
    }

    var songs: [Track] { saved.songs }
    var recent: [Track] { saved.recent }
    /// Newest first.
    var items: [MusicItem] { saved.items }
    func items(_ kind: String) -> [MusicItem] { saved.items.filter { $0.kind == kind } }

    func has(_ track: Track) -> Bool { saved.songs.contains { $0.videoId == track.videoId } }
    func has(_ id: String) -> Bool { saved.items.contains { $0.id == id } }

    func toggle(_ track: Track) {
        if has(track) {
            saved.songs.removeAll { $0.videoId == track.videoId }
        } else {
            saved.songs.insert(track, at: 0)
        }
    }

    func toggle(_ item: MusicItem) {
        if has(item.id) {
            saved.items.removeAll { $0.id == item.id }
        } else {
            saved.items.insert(item, at: 0)
        }
    }

    func played(_ track: Track) {
        saved.recent = Array(([track] + saved.recent.filter { $0.videoId != track.videoId }).prefix(50))
    }

    private func save() {
        do {
            try FileManager.default.createDirectory(at: .applicationSupportDirectory, withIntermediateDirectories: true)
            try JSONEncoder().encode(saved).write(to: Self.file, options: .atomic)
        } catch {
            NSLog("library not saved: \(error)")
        }
    }
}
