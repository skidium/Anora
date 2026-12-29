import Foundation
import Network

/// What the app last told its widgets, which run apart from it.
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

    /// A file both can open. Nil when the app was installed without the shared folder.
    static let file: URL? = {
        // The app the widgets are in, then the widgets: signing apps don't always treat both the same.
        let inside = Bundle.main.bundleURL.pathExtension == "appex"
        let app = inside ? Bundle(url: Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()) : nil
        let names = [app, Bundle.main].compactMap { $0 }.flatMap(groups) + ["group.app.anora.ios"]
        return names.lazy.compactMap { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0) }.first?.appending(path: "widget.json")
    }()

    /// Signing apps give the folder another name. Some note it in Info.plist, the rest only in the profile they add.
    private static func groups(_ bundle: Bundle) -> [String] {
        let noted = bundle.object(forInfoDictionaryKey: "ALTAppGroups") as? [String] ?? []
        guard let data = try? Data(contentsOf: bundle.bundleURL.appending(path: "embedded.mobileprovision")),
              let start = data.range(of: Data("<?xml".utf8)), let end = data.range(of: Data("</plist>".utf8), in: start.lowerBound..<data.endIndex),
              let profile = try? PropertyListSerialization.propertyList(from: data[start.lowerBound..<end.upperBound], format: nil) as? [String: Any],
              let rights = profile["Entitlements"] as? [String: Any] else { return noted }
        let granted = rights["com.apple.security.application-groups"] as? [String] ?? []
        // Anora's own first, as the app and its widgets must pick the same one.
        return noted + granted.filter { $0.contains("anora") } + granted.filter { !$0.contains("anora") }
    }

    /// Without a shared folder the app hands it over here, on this iPhone only.
    static let port: NWEndpoint.Port = 47328

    /// The shared file, or what the app answers, or what it answered last.
    static func read(_ done: @escaping (WidgetState) -> Void) {
        func state(_ data: Data?) -> WidgetState? { data.flatMap { try? JSONDecoder().decode(WidgetState.self, from: $0) } }
        if let found = state(file.flatMap { try? Data(contentsOf: $0) }) { return done(found) }
        let last = URL.cachesDirectory.appending(path: "widget.json")
        Question().ask { answer in
            if let found = state(answer) {
                try? answer?.write(to: last, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
                done(found)
            } else {
                done(state(try? Data(contentsOf: last)) ?? WidgetState())
            }
        }
    }
}

/// One question to the running app. Everything after `ask` happens on `queue`.
private final class Question: @unchecked Sendable {
    private let queue = DispatchQueue(label: "anora.widget")
    private let link = NWConnection(host: "127.0.0.1", port: WidgetState.port, using: .tcp)
    private var got = Data()
    private var done: ((Data?) -> Void)?

    func ask(_ done: @escaping (Data?) -> Void) {
        self.done = done
        link.stateUpdateHandler = { [self] state in
            switch state {
            case .ready: more()
            case .waiting, .failed: finish(nil)
            default: break
            }
        }
        link.start(queue: queue)
        // An app iOS has paused takes the call but never answers.
        queue.asyncAfter(deadline: .now() + 3) { [self] in finish(nil) }
    }

    private func more() {
        link.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) { [self] data, _, end, error in
            if let data { got.append(data) }
            if end { finish(got) } else if error != nil { finish(nil) } else { more() }
        }
    }

    private func finish(_ data: Data?) {
        guard let done else { return }
        self.done = nil
        link.stateUpdateHandler = nil
        link.cancel()
        done(data)
    }
}
