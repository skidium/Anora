import Foundation

/// What the app last told its widgets. They run apart from it, so it goes through a file both can open.
struct WidgetState: Codable {
    struct Song: Codable, Identifiable {
        var id: String
        var title: String
        var artist: String
        var cover: Data?
    }

    var song: Song?
    var playing = false
    var recent: [Song] = []

    /// Nil when the app was installed without the shared folder.
    static let file: URL? = {
        // AltStore and SideStore give the folder another name, and note it here.
        let names = Bundle.main.object(forInfoDictionaryKey: "ALTAppGroups") as? [String] ?? ["group.app.anora.ios"]
        return names.lazy.compactMap { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0) }.first?.appending(path: "widget.json")
    }()

    static func read() -> WidgetState {
        guard let file, let data = try? Data(contentsOf: file) else { return WidgetState() }
        return (try? JSONDecoder().decode(WidgetState.self, from: data)) ?? WidgetState()
    }

    func write() throws {
        guard let file = Self.file else { return }
        try JSONEncoder().encode(self).write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
