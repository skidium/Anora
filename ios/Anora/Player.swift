import AVFoundation
import MediaPlayer
import SwiftUI

/// Mirrors the Rust player for the views, and ties it to the lock screen,
/// Control Center, headphones and interruptions.
@MainActor @Observable
final class Player {
    struct Output {
        var name: String
        var icon: String
    }

    /// Without the position: that changes all the time, and every view reading this would redraw with it.
    private(set) var state = PlayerState()
    private(set) var track: Track?
    private(set) var queue: [QueueEntry] = []
    private(set) var queueIndex = -1
    private(set) var lyrics: Lyrics?
    private(set) var lyricsLoading = false
    /// The Bluetooth or AirPlay device playing, if not the phone itself.
    private(set) var output: Output?
    /// Which way the last skip went, for the name to slide along.
    private(set) var forward = true
    /// When the song last changed.
    @ObservationIgnored private(set) var changedAt = Date.distantPast
    /// The moving cover of the playing song's album, once it is on the phone.
    private(set) var film: (album: String, file: String)?
    /// Shown once as an alert.
    var problem: String?

    @ObservationIgnored private var pendingDirection: (forward: Bool, until: Date)?
    @ObservationIgnored private var sampled = 0.0
    @ObservationIgnored private var sampledAt = Date.now
    /// The system took the output away, so it has to be opened again.
    @ObservationIgnored private var outputLost = false
    @ObservationIgnored private var shownPosition = 0.0
    /// The last song counted as played: the one left from last time isn't, until it plays.
    @ObservationIgnored private var heard: String?
    /// The album `film` was last looked up for.
    @ObservationIgnored private var filmAlbum: String?
    @ObservationIgnored private var artwork: (url: String, image: MPMediaItemArtwork)?
    @ObservationIgnored weak var library: Library?

    /// The play button follows the finger, not the network.
    var playing: Bool { state.wantPlay && state.status != "error" }
    var duration: Double { state.duration ?? 0 }
    var history: [QueueEntry] { queueIndex > 0 ? Array(queue[..<min(queueIndex, queue.count)]) : [] }
    /// What the song was started from.
    var source: QueueSource? { queue.indices.contains(queueIndex) ? queue[queueIndex].source : nil }
    /// Whether a list's song is the one playing, also when its video was tapped.
    func isCurrent(_ videoId: String) -> Bool {
        guard let track else { return false }
        return track.videoId == videoId
            || (queue.indices.contains(queueIndex) && queue[queueIndex].track.videoId == track.videoId && queue[queueIndex].picked == videoId)
    }
    /// Whether an album, playlist, artist or song is what's playing.
    func isPlaying(_ item: MusicItem) -> Bool {
        if item.track != nil { return isCurrent(item.id) }
        guard track != nil, let source, let id = source.id, ["album", "playlist", "artist"].contains(source.kind) else { return false }
        func bare(_ id: String) -> Substring { id.hasPrefix("VL") ? id.dropFirst(2) : id[...] }
        return bare(id) == bare(item.id)
    }
    var upcoming: [QueueEntry] { queueIndex + 1 < queue.count ? Array(queue[(queueIndex + 1)...]) : [] }

    /// Smooth between the samples taken four times a second.
    func position(at date: Date = .now) -> Double {
        guard state.status == "playing" else { return sampled }
        let speed = state.speed ?? 1
        let now = sampled + max(0, date.timeIntervalSince(sampledAt)) * speed
        return duration > 0 ? min(now, duration) : now
    }

    init() {
        observeSystem()
        Task { [weak self] in
            while let self {
                await self.refresh()
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    // MARK: Commands

    func play(_ tracks: [Track], from start: Int = 0, source: QueueSource, shuffle: Bool? = nil) {
        let playable = tracks.filter(\.playable)
        guard !playable.isEmpty else { return }
        let first = tracks.indices.contains(start) ? playable.firstIndex(of: tracks[start]) ?? 0 : 0
        begin(Command(cmd: "play_tracks", tracks: playable, start: first, source: source, shuffle: shuffle))
    }

    func shuffle(_ tracks: [Track], source: QueueSource) {
        play(tracks, from: tracks.indices.randomElement() ?? 0, source: source, shuffle: true)
    }

    func play(_ track: Track, source: QueueSource) {
        begin(Command(cmd: "play_track", track: track, source: source))
    }

    func station(_ track: Track) {
        // Waits for the station's songs, so it stays off the player's queue.
        begin(Command(cmd: "radio", track: track), on: Core.pages)
    }

    func enqueue(_ tracks: [Track], next: Bool) {
        begin(Command(cmd: "enqueue", tracks: tracks.filter(\.playable), next: next))
    }

    func resume() {
        state.wantPlay = true
        if outputLost, state.device == nil {
            outputLost = false
            begin(Command(cmd: "reopen_output", play: true))
        } else {
            begin(Command(cmd: "play"))
        }
    }

    func pause() {
        sampled = position()
        state.wantPlay = false
        state.status = "paused"
        // `refresh` sees no change after this, and the lock screen would go on counting.
        showNowPlaying()
        send(Command(cmd: "pause"))
    }

    func toggle() { playing ? pause() : resume() }
    func next() {
        pendingDirection = (true, .now + 2)
        begin(Command(cmd: "next"))
    }
    func back() {
        pendingDirection = (false, .now + 2)
        begin(Command(cmd: "back"))
    }
    func jump(to entry: QueueEntry) { edit(entry) { Command(cmd: "jump", index: $0) } }
    func remove(_ entry: QueueEntry) { edit(entry) { Command(cmd: "remove", index: $0) } }

    func move(_ from: Int, to: Int) {
        guard upcoming.indices.contains(from), upcoming.indices.contains(to) else { return }
        // Rows are counted after the playing song.
        let first = queueIndex + 1
        // Shown at once, so the row doesn't jump back until the answer comes.
        queue.insert(queue.remove(at: first + from), at: first + to)
        send(Command(cmd: "move", from: first + from, to: Double(first + to)))
    }

    func seek(to seconds: Double) {
        sampled = seconds
        sampledAt = .now
        send(Command(cmd: "seek", to: seconds))
    }

    /// The computer's, while its music is controlled.
    func setVolume(_ level: Double) {
        state.volume = level
        send(Command(cmd: "volume", to: level))
    }

    func toggleShuffle() { send(Command(cmd: "shuffle")) }
    func cycleRepeat() { send(Command(cmd: "repeat")) }
    func setShuffle(_ on: Bool) { if state.shuffle != on { toggleShuffle() } }
    /// "off", "all" or "one", which the button goes through in this order.
    func setRepeat(_ mode: String) {
        let order = ["off", "all", "one"]
        guard let from = order.firstIndex(of: state.repeat), let to = order.firstIndex(of: mode) else { return }
        for _ in 0..<((to - from + 3) % 3) { cycleRepeat() }
    }
    /// Forward, or back when below zero. Past the end is the next song.
    func skip(_ seconds: Double) {
        let to = position() + seconds
        if duration > 0, to >= duration { next() } else { seek(to: max(0, to)) }
    }
    func toggleAutoplay() { send(Command(cmd: "autoplay", on: !state.autoplay)) }

    private func edit(_ entry: QueueEntry, _ command: (Int) -> Command) {
        if let i = queue.firstIndex(of: entry) { begin(command(i)) }
    }

    /// For commands that may start sound: iOS wants the audio session first.
    /// That can take a while, so it happens on the command's queue and not on the screen's thread.
    private func begin(_ command: Command, on queue: DispatchQueue = Core.player) {
        // Siri and calls take the output away, and a new song would play into nothing.
        if outputLost, state.device == nil {
            outputLost = false
            begin(Command(cmd: "reopen_output", play: playing))
        }
        // The sound comes out of the computer.
        if state.device != nil { return send(command, on: queue) }
        send(command, on: queue) {
            let session = AVAudioSession.sharedInstance()
            do {
                if session.category != .playback { try session.setCategory(.playback, mode: .default, policy: .longFormAudio) }
                try session.setActive(true)
            } catch {
                throw CoreError(errorDescription: "The sound couldn't start: \(error.localizedDescription)")
            }
        }
    }

    private func send(_ command: Command, on queue: DispatchQueue = Core.player, first: @escaping () throws -> Void = {}) {
        Task {
            do {
                let _: Nothing? = try await Core.call(command, on: queue, first: first)
            } catch {
                problem = error.localizedDescription
            }
            await refresh()
        }
    }

    // MARK: Following the Rust player

    func refresh() async {
        guard var new: PlayerState = try? await Core.call(Command(cmd: "state"), on: Core.player) else { return }
        if let track = new.track { new.track = library?.mobile.edited(track) ?? track }
        let old = state
        sampled = new.position
        sampledAt = .now
        new.position = 0
        let changed = new.entryId != old.entryId || new.track?.videoId != old.track?.videoId
        if changed {
            if let pendingDirection, pendingDirection.until > .now {
                forward = pendingDirection.forward
            } else if let id = new.entryId, let index = queue.firstIndex(where: { $0.entryId == id }), queueIndex >= 0 {
                forward = index >= queueIndex
            } else {
                forward = true
            }
            pendingDirection = nil
            changedAt = .now
            if let track = new.track { loadLyrics(track) }
        }
        if new.track != track { track = new.track }
        // A lookup that found nothing may have failed: each song tries again.
        if changed, film == nil { filmAlbum = nil }
        findFilm()
        if new != old { state = new }
        if new.shuffle != old.shuffle || new.repeat != old.repeat { showModes() }
        if let error = new.error, error != old.error { problem = error }
        if new.revision != old.revision, let list: QueueList = try? await Core.call(Command(cmd: "queue"), on: Core.player) {
            queue = list.entries
            queueIndex = list.index
            // The neighbours' covers, so a skip has them at hand.
            for url in [upcoming.first, history.last].compactMap({ $0?.track.thumbnail }) {
                Task {
                    _ = await ImageLoader.load(url, pixels: 1200)
                    _ = await ImageLoader.blurred(url)
                }
            }
        }
        // The music came over from the computer: it's a start like any other.
        if new.resume == true, old.resume != true { resume() }
        if new.wantPlay, new.device == nil, new.entryId != heard, let track = new.track {
            heard = new.entryId
            Task {
                // Home redraws for this, so not while the new name slides in.
                try? await Task.sleep(for: .seconds(1))
                library?.played(state.entryId == new.entryId ? self.track ?? track : track)
            }
        }
        if new.songs != old.songs { Task { await library?.mobile.phone.load() } }
        let jumped = abs(sampled - shownPosition) > 2
        if new.track != old.track || new.status != old.status || new.duration != old.duration || new.device != old.device || jumped { showNowPlaying() }
        shownPosition = sampled
    }

    /// Fetches the album's moving cover before the player is opened. Called on every
    /// refresh, as the album can come a moment after the song.
    private func findFilm() {
        let wanted = (library?.mobile.choices.movingCovers ?? false) && !UIAccessibility.isReduceMotionEnabled
        let album = wanted ? track?.filmAlbum : nil
        guard album != filmAlbum else { return }
        filmAlbum = album
        if film != nil { withAnimation(.smooth(duration: 0.5)) { film = nil } }
        guard let album, let track else { return }
        Task {
            let file: String? = try? await Core.call(Command(cmd: "moving_cover", track: track))
            guard let file, filmAlbum == album else { return }
            withAnimation(.smooth(duration: 0.5)) { film = (album, file) }
        }
    }

    func reloadLyrics() {
        if let track { loadLyrics(track) }
    }

    private func loadLyrics(_ track: Track) {
        lyrics = nil
        lyricsLoading = library?.mobile.choices.showLyrics ?? true
        guard lyricsLoading else { return }
        Task {
            let sources = library?.mobile.sources(for: track)
            let prefer = library?.mobile.preferSyllables
            let found: Lyrics? = try? await Core.call(Command(cmd: "lyrics", track: track, sources: sources, preferSyllables: prefer))
            guard state.track?.videoId == track.videoId, lyricsLoading else { return }
            lyrics = found
            lyricsLoading = false
        }
    }

    // MARK: The system

    /// The lock screen's star.
    func showStar() { MPRemoteCommandCenter.shared().likeCommand.isActive = track.map { library?.has($0) ?? false } ?? false }

    /// What the system answers a shuffle or repeat request by.
    private func showModes() {
        let remote = MPRemoteCommandCenter.shared()
        remote.changeShuffleModeCommand.currentShuffleType = state.shuffle ? .items : .off
        remote.changeRepeatModeCommand.currentRepeatType = state.repeat == "one" ? .one : state.repeat == "all" ? .all : .off
    }

    private func showNowPlaying() {
        showStar()
        WidgetFeed.update()
        DiscordStatus.shared.update()
        let center = MPNowPlayingInfoCenter.default()
        // The lock screen is for what this phone plays.
        guard let track, state.device == nil else {
            center.nowPlayingInfo = nil
            return
        }
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: track.title,
            MPMediaItemPropertyArtist: track.artistLine,
            MPMediaItemPropertyIsExplicit: track.explicit,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: position(),
            MPNowPlayingInfoPropertyPlaybackRate: state.status == "playing" ? 1.0 : 0.0,
        ]
        info[MPMediaItemPropertyAlbumTitle] = track.album?.name
        info[MPMediaItemPropertyPlaybackDuration] = state.duration
        if let url = track.thumbnail {
            if artwork?.url == url {
                info[MPMediaItemPropertyArtwork] = artwork?.image
            } else {
                Task {
                    guard let image = await ImageLoader.load(url, pixels: 600), self.track?.thumbnail == url else { return }
                    artwork = (url, Self.systemArtwork(image))
                    showNowPlaying()
                }
            }
        }
        center.nowPlayingInfo = info
        center.playbackState = playing ? .playing : .paused
    }

    /// Outside the main actor: the system asks for the picture on its own thread.
    private nonisolated static func systemArtwork(_ image: UIImage) -> MPMediaItemArtwork {
        MPMediaItemArtwork(boundsSize: image.size) { _ in image }
    }

    private func observeSystem() {
        let remote = MPRemoteCommandCenter.shared()
        func on(_ command: MPRemoteCommand, _ run: @escaping @MainActor (Player, MPRemoteCommandEvent) -> Void) {
            command.addTarget { [weak self] event in
                Task { @MainActor in if let self { run(self, event) } }
                return .success
            }
        }
        on(remote.playCommand) { p, _ in p.resume() }
        on(remote.pauseCommand) { p, _ in p.pause() }
        on(remote.togglePlayPauseCommand) { p, _ in p.toggle() }
        on(remote.nextTrackCommand) { p, _ in p.next() }
        on(remote.previousTrackCommand) { p, _ in p.back() }
        remote.likeCommand.localizedTitle = "Favourite"
        on(remote.likeCommand) { p, _ in
            if let track = p.track { p.library?.toggle(track) }
            p.showStar()
        }
        on(remote.changePlaybackPositionCommand) { p, event in
            if let to = (event as? MPChangePlaybackPositionCommandEvent)?.positionTime { p.seek(to: to) }
        }
        // Not the skip-by-seconds commands: they take the place of the lock screen's next and back buttons.
        on(remote.changeShuffleModeCommand) { p, event in
            if let type = (event as? MPChangeShuffleModeCommandEvent)?.shuffleType { p.setShuffle(type != .off) }
        }
        on(remote.changeRepeatModeCommand) { p, event in
            if let type = (event as? MPChangeRepeatModeCommandEvent)?.repeatType { p.setRepeat(type == .one ? "one" : type == .all ? "all" : "off") }
        }

        let center = NotificationCenter.default
        center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            let info = note.userInfo
            let began = info?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.began.rawValue
            let options = AVAudioSession.InterruptionOptions(rawValue: info?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
            Task { @MainActor in self?.interrupted(began: began, resume: options.contains(.shouldResume)) }
        }
        center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                self?.interrupted(began: true, resume: false)
            }
        }
        center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            // Headphones pulled out: stop, as every player does.
            let unplugged = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
            Task { @MainActor in
                self?.readOutput()
                if unplugged, let self, self.playing, self.state.device == nil { self.pause() }
            }
        }
        for (name, on) in [(UIApplication.willEnterForegroundNotification, true), (UIApplication.didEnterBackgroundNotification, false)] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.awake(on) }
            }
        }
        awake(true)
        readOutput()
    }

    /// Out of sight, the connection to a computer rests.
    private func awake(_ on: Bool) {
        let name = UIDevice.current.name
        Task { let _: Nothing? = try? await Core.call(Command(cmd: "remote_awake", on: on, name: name)) }
    }

    private func readOutput() {
        let port = AVAudioSession.sharedInstance().currentRoute.outputs.first
        switch port?.portType {
        case .airPlay: output = Output(name: port?.portName ?? "", icon: "airplay.audio")
        case .bluetoothA2DP, .bluetoothLE, .bluetoothHFP: output = Output(name: port?.portName ?? "", icon: "headphones")
        default: output = nil
        }
    }

    private func interrupted(began: Bool, resume: Bool) {
        if began {
            outputLost = track != nil
            if playing, state.device == nil { pause() }
        } else if resume, track != nil, state.device == nil {
            outputLost = true
            self.resume()
        }
    }
}
