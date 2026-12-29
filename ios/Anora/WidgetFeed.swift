import Network
import SwiftUI
import WidgetKit

/// Keeps the widgets up to date with the player.
@MainActor
enum WidgetFeed {
    private static var shown: [String] = []
    private static var work: Task<Void, Never>?
    private static var door: NWListener?

    static func update() {
        let track = Shared.player.track, playing = Shared.player.playing, recent = Array(Shared.library.recent.prefix(4))
        let new = ["\(playing)"] + ([track].compactMap { $0 } + recent).flatMap { [$0.videoId, $0.title, $0.artistLine, $0.thumbnail ?? ""] }
        guard new != shown else { return }
        shown = new
        work?.cancel()
        work = Task {
            var state = WidgetState(playing: playing)
            if let track { state.song = await song(track, pixels: 544) }
            for track in recent { state.recent.append(await song(track, pixels: 226)) }
            guard !Task.isCancelled else { return }
            guard let data = try? JSONEncoder().encode(state) else { return }
            if let file = WidgetState.file {
                do { try data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication]) } catch { NSLog("widgets not told: \(error)") }
            }
            offer(data)
        }
    }

    /// Lets the widgets ask for it too, then has them look. The door is new each time, since iOS shuts it while the app is paused.
    private static func offer(_ data: Data) {
        door?.stateUpdateHandler = nil
        door?.cancel()
        let options = NWParameters.tcp
        options.allowLocalEndpointReuse = true
        options.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: WidgetState.port)
        door = try? NWListener(using: options)
        door?.newConnectionHandler = { link in
            link.start(queue: .main)
            link.send(content: data, contentContext: .finalMessage, isComplete: true, completion: .contentProcessed { _ in link.cancel() })
        }
        door?.stateUpdateHandler = { state in
            switch state {
            case .ready, .failed, .waiting: WidgetCenter.shared.reloadAllTimelines()
            default: break
            }
        }
        if let door { door.start(queue: .main) } else { WidgetCenter.shared.reloadAllTimelines() }
    }

    private static func song(_ track: Track, pixels: CGFloat) async -> WidgetState.Song {
        var image: UIImage?
        if let url = track.thumbnail { image = await ImageLoader.load(url, pixels: pixels) }
        // A widget has little memory, and a cover from a file can be of any size.
        let small = await image?.byPreparingThumbnail(ofSize: CGSize(width: pixels, height: pixels * (image.map { $0.size.height / max(1, $0.size.width) } ?? 1)))
        return .init(id: track.videoId, title: track.title, artist: track.artistLine, cover: small?.jpegData(compressionQuality: 0.8))
    }
}
