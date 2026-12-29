import SwiftUI
import WidgetKit

/// Keeps the widgets up to date with the player.
@MainActor
enum WidgetFeed {
    private static var shown: [String] = []
    private static var work: Task<Void, Never>?

    static func update() {
        let track = Shared.player.track, playing = Shared.player.playing, recent = Array(Shared.library.recent.prefix(4))
        let new = ["\(playing)"] + ([track].compactMap { $0 } + recent).flatMap { [$0.videoId, $0.title, $0.artistLine, $0.thumbnail ?? ""] }
        guard WidgetState.file != nil, new != shown else { return }
        shown = new
        work?.cancel()
        work = Task {
            var state = WidgetState(playing: playing)
            if let track { state.song = await song(track, pixels: 544) }
            for track in recent { state.recent.append(await song(track, pixels: 226)) }
            guard !Task.isCancelled else { return }
            do { try state.write() } catch { NSLog("widgets not told: \(error)") }
            WidgetCenter.shared.reloadAllTimelines()
        }
    }

    private static func song(_ track: Track, pixels: CGFloat) async -> WidgetState.Song {
        var image: UIImage?
        if let url = track.thumbnail { image = await ImageLoader.load(url, pixels: pixels) }
        // A widget has little memory, and a cover from a file can be of any size.
        let small = await image?.byPreparingThumbnail(ofSize: CGSize(width: pixels, height: pixels * (image.map { $0.size.height / max(1, $0.size.width) } ?? 1)))
        return .init(id: track.videoId, title: track.title, artist: track.artistLine, cover: small?.jpegData(compressionQuality: 0.8))
    }
}
