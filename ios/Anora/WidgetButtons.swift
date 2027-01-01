import AppIntents

// What the widgets' buttons do, run by iOS in the app. Kept out of Siri and the Shortcuts app.

struct ButtonError: Error, CustomLocalizedStringResourceConvertible {
    var localizedStringResource: LocalizedStringResource
}

@MainActor
private enum Buttons {
    static var player: Player { Shared.player }
    static var library: Library { Shared.library }

    /// The app may only just have been started for this.
    static func ready(playing: Bool = false) async throws {
        await library.mobile.start()
        await player.refresh()
        if playing, player.track == nil { throw ButtonError(localizedStringResource: "Nothing is playing in Anora.") }
    }

    /// Stays until the music runs: iOS may put the app to sleep once a button is done.
    static func start(_ run: () -> Void) async throws {
        player.problem = nil
        run()
        for _ in 0..<80 {
            try await Task.sleep(for: .milliseconds(100))
            if let problem = player.problem {
                player.problem = nil
                throw ButtonError(localizedStringResource: "\(problem)")
            }
            if player.state.status == "playing" { return }
        }
    }
}

/// The widgets' play button.
struct PlayPauseIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play or Pause"
    static let isDiscoverable = false

    @MainActor func perform() async throws -> some IntentResult {
        try await Buttons.ready()
        if Buttons.player.track == nil {
            guard let last = Buttons.library.recent.first else { throw ButtonError(localizedStringResource: "Nothing is playing in Anora.") }
            try await Buttons.start { Buttons.player.play(last, source: .library) }
        } else if Buttons.player.playing { Buttons.player.pause() } else { try await Buttons.start { Buttons.player.resume() } }
        return .result()
    }
}

/// A cover on the Recently Played widget.
struct PlayRecentIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play a Recent Song"
    static let isDiscoverable = false
    @Parameter(title: "Song") var id: String

    @MainActor func perform() async throws -> some IntentResult {
        try await Buttons.ready()
        guard let track = Buttons.library.recent.first(where: { $0.videoId == id }) else { throw ButtonError(localizedStringResource: "That song is no longer in Recently Played.") }
        try await Buttons.start { Buttons.player.play(track, source: .library) }
        return .result()
    }
}

struct NextSongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Next Song"
    static let isDiscoverable = false

    @MainActor func perform() async throws -> some IntentResult {
        try await Buttons.ready(playing: true)
        try await Buttons.start { Buttons.player.next() }
        return .result()
    }
}

struct PreviousSongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Previous Song"
    static let isDiscoverable = false

    @MainActor func perform() async throws -> some IntentResult {
        try await Buttons.ready(playing: true)
        try await Buttons.start { Buttons.player.back() }
        return .result()
    }
}
