import AVFoundation
import SwiftUI
import UniformTypeIdentifiers

struct PersonalPlaylist: Codable, Identifiable {
    var id = UUID()
    var name: String
    var tracks: [Track] = []
}

struct Listen: Codable, Identifiable {
    var id = UUID()
    var track: Track
    var date = Date.now
}

/// Phone-owned data. Audio files live in the app's Documents directory.
@MainActor @Observable
final class MobileStore {
    private struct Saved: Codable {
        var playlists: [PersonalPlaylist] = []
        var files: [Track] = []
        var listens: [Listen] = []
        var playback = PlaybackOptions()
        var privateSession = false
        var lyricOrder: [String]?
        var disabledLyrics: Set<String>?
        var lyricOverrides: [String: String]?
        var preferSyllables: Bool?
        var edits: [String: Track]?
        var choices: Choices?
    }
    private static let disk = DispatchQueue(label: "anora.mobile-library", qos: .utility)
    private static let file = URL.applicationSupportDirectory.appending(path: "mobile-library.json")
    static let audio = URL.documentsDirectory.appending(path: "Audio", directoryHint: .isDirectory)
    private(set) var playlists: [PersonalPlaylist] = []
    private(set) var files: [Track] = []
    private(set) var listens: [Listen] = []
    let phone = PhoneFiles()
    var choices = Choices() { didSet { if choices != oldValue { chose(oldValue) } } }
    /// Goes up when the pages have to load again, in another language for one.
    private(set) var feeds = 0
    /// Nothing is sent while the saved choices are being read.
    @ObservationIgnored private var ready = false
    @ObservationIgnored private var starting: Task<Void, Never>?
    var playback = PlaybackOptions() { didSet { save() } }
    var privateSession = false { didSet { save() } }
    static let lyricProviders: [(String, String)] = [
        ("local", "Local Lyrics"), ("lrc-red", "lrc.red"), ("bini", "BiniLyrics"),
        ("zarz", "Zarz Apple Music"), ("paxsenix", "Paxsenix"), ("lyricsflow", "LyricsFlow"),
        ("better-lyrics", "BetterLyrics"),
        ("better-lyrics-portato", "BetterLyrics Portato"), ("lyrics-plus", "LyricsPlus"),
        ("unison", "Unison"), ("liriqo", "LiriQo"), ("amll", "AMLL TTML DB"), ("spicy-lyrics", "Spicy Lyrics"),
        ("netease", "NetEase Cloud Music"), ("petit-lyrics", "PetitLyrics"),
        ("youtube-captions", "YouTube captions"), ("youtube-music", "YouTube Music"),
        ("kugou", "KuGou"), ("lrclib", "LRCLIB"), ("genius", "Genius")
    ]
    /// A saved order, with sources added since put behind the one they are listed after.
    static func ordered(_ saved: [String]) -> [String] {
        var order = saved
        for (index, source) in lyricProviders.enumerated() where !order.contains(source.0) {
            let before = index > 0 ? order.firstIndex(of: lyricProviders[index - 1].0) : nil
            order.insert(source.0, at: before.map { $0 + 1 } ?? 0)
        }
        return order
    }
    private(set) var edits: [String: Track] = [:]
    var lyricOrder: [String] = MobileStore.lyricProviders.map(\.0) { didSet { save() } }
    var disabledLyrics: Set<String> = [] { didSet { save() } }
    var lyricOverrides: [String: String] = [:] { didSet { save() } }
    var preferSyllables = false { didSet { save() } }

    func sources(for track: Track) -> [String] {
        if let source = lyricOverrides[track.videoId] { return [source] }
        return lyricOrder.filter { !disabledLyrics.contains($0) }
    }
    @ObservationIgnored private var timer: Task<Void, Never>?
    private(set) var sleepEnd: Date?

    init() {
        read()
        ready = true
    }

    private func read() {
        guard let data = try? Data(contentsOf: Self.file),
              let saved = try? JSONDecoder().decode(Saved.self, from: data) else { return }
        choices = saved.choices ?? Choices()
        playlists = saved.playlists
        edits = saved.edits ?? [:]
        files = saved.files
        listens = saved.listens
        playback = saved.playback
        privateSession = saved.privateSession
        lyricOrder = Self.ordered(saved.lyricOrder ?? [])
        disabledLyrics = saved.disabledLyrics ?? []
        lyricOverrides = saved.lyricOverrides ?? [:]
        preferSyllables = saved.preferSyllables ?? false
        // Container paths can change after a reinstall or restore.
        files = files.map { track in
            var track = track
            if let path = track.localPath {
                track.localPath = Self.audio.appending(path: URL(fileURLWithPath: path).lastPathComponent).path
            }
            return track
        }
    }

    private func save() {
        guard ready else { return }
        let saved = Saved(playlists: playlists, files: files, listens: listens, playback: playback, privateSession: privateSession,
                          lyricOrder: lyricOrder, disabledLyrics: disabledLyrics, lyricOverrides: lyricOverrides, preferSyllables: preferSyllables, edits: edits, choices: choices)
        let file = Self.file
        Self.disk.async {
            do {
                try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
                try JSONEncoder().encode(saved).write(to: file, options: .atomic)
            } catch { NSLog("Could not save mobile library: %@", error.localizedDescription) }
        }
    }

    /// Tells Rust the choices, once and before the first page: that opens in the right language then.
    func start() async {
        if starting == nil {
            starting = Task {
                await sendPlace()
                await sendOptions()
                await applyPlayback()
                await send(Command(cmd: "private", on: privateSession))
                await send(Command(cmd: "restore"))
                // Also finds the downloads again after an update: iOS moves the app's folder then.
                phone.scan()
            }
        }
        await starting?.value
    }

    private func send(_ command: Command) async {
        do { let _: Nothing? = try await Core.call(command, on: Core.player) } catch { NSLog("%@ not taken: %@", command.cmd, error.localizedDescription) }
    }

    private func sendPlace() async {
        let here = Locale.current
        await send(Command(cmd: "locale", hl: choices.language.isEmpty ? here.language.languageCode?.identifier ?? "en" : choices.language,
                           gl: choices.region.isEmpty ? here.region?.identifier ?? "US" : choices.region))
    }

    func sendOptions() async {
        let c = choices
        await send(Command(cmd: "options", options: Options(
            content: .init(hideExplicit: c.hideExplicit, artistArt: c.artistArt, catalogue: c.catalogue ?? "you-tube-music"),
            library: .init(folders: c.folders.compactMap(path), localEverywhere: c.ownFiles, favouritesOnYoutube: c.favouritesOnYoutube, localSort: c.localSort),
            lyrics: .init(providers: lyricOrder, disabled: Array(disabledLyrics), preferSyllables: preferSyllables),
            scrobble: .init(lastfmEnabled: c.lastfm, listenbrainzEnabled: c.listenbrainz, sendNowPlaying: c.nowPlaying),
            downloads: .init(folder: PhoneFiles.folder.path, embedArtwork: c.embedArtwork, embedLyrics: c.embedLyrics))))
    }

    private func chose(_ old: Choices) {
        guard ready else { return }
        save()
        let new = choices
        Task {
            let moved = new.language != old.language || new.region != old.region
            if moved { await sendPlace() }
            await sendOptions()
            if moved || new.hideExplicit != old.hideExplicit || (new.catalogue ?? "you-tube-music") != (old.catalogue ?? "you-tube-music") { feeds += 1 }
            if new.folders != old.folders { phone.scan() } else if new.localSort != old.localSort { await phone.load() }
        }
    }

    /// Folders outside Anora stay open for as long as it runs.
    @ObservationIgnored private var opened: [Data: String] = [:]
    private func path(_ folder: Choices.Folder) -> String? {
        if let path = opened[folder.bookmark] { return path }
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: folder.bookmark, bookmarkDataIsStale: &stale), url.startAccessingSecurityScopedResource() else { return nil }
        opened[folder.bookmark] = url.path
        return url.path
    }

    func addFolder(_ url: URL) throws {
        let access = url.startAccessingSecurityScopedResource()
        defer { if access { url.stopAccessingSecurityScopedResource() } }
        guard !choices.folders.contains(where: { path($0) == url.path }) else { return }
        choices.folders.append(.init(name: url.lastPathComponent, bookmark: try url.bookmarkData()))
    }

    func edited(_ track: Track) -> Track {
        var result = edits[track.videoId] ?? track
        if let local = files.first(where: { $0.videoId == track.videoId }) { result.localPath = local.localPath }
        return result
    }

    func saveEdit(_ track: Track) { edits[track.videoId] = track; save() }
    func revertEdit(_ id: String) { edits.removeValue(forKey: id); save() }

    func create(_ name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        playlists.insert(PersonalPlaylist(name: name), at: 0)
        save()
    }
    func rename(_ id: UUID, to name: String) {
        guard let i = playlists.firstIndex(where: { $0.id == id }), !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        playlists[i].name = name
        save()
    }
    func delete(_ id: UUID) { playlists.removeAll { $0.id == id }; save() }
    func add(_ track: Track, to id: UUID) {
        guard let i = playlists.firstIndex(where: { $0.id == id }) else { return }
        if !playlists[i].tracks.contains(where: { $0.videoId == track.videoId }) {
            playlists[i].tracks.append(track)
            save()
        }
    }
    func remove(_ offsets: IndexSet, from id: UUID) {
        guard let i = playlists.firstIndex(where: { $0.id == id }) else { return }
        playlists[i].tracks.remove(atOffsets: offsets)
        save()
    }
    func move(_ offsets: IndexSet, to: Int, in id: UUID) {
        guard let i = playlists.firstIndex(where: { $0.id == id }) else { return }
        playlists[i].tracks.move(fromOffsets: offsets, toOffset: to)
        save()
    }
    func record(_ track: Track) {
        guard !privateSession else { return }
        listens.insert(Listen(track: track), at: 0)
        if listens.count > 20000 { listens.removeLast(listens.count - 20000) }
        save()
    }
    func clearHistory() { listens.removeAll(); save() }

    func cancelSleep() {
        timer?.cancel()
        timer = nil
        sleepEnd = nil
        Task { let _: Nothing? = try? await Core.call(Command(cmd: "sleep_gain", gain: 1), on: Core.player) }
    }

    func startSleep(minutes: Int, player: Player) {
        cancelSleep()
        let end = Date.now.addingTimeInterval(Double(minutes * 60))
        sleepEnd = end
        timer = Task { @MainActor in
            while !Task.isCancelled {
                let left = end.timeIntervalSinceNow
                if left <= 0 {
                    player.pause()
                    cancelSleep()
                    return
                }
                if left < 30 {
                    let gain = sin(max(0, left) / 30 * .pi / 2)
                    let _: Nothing? = try? await Core.call(Command(cmd: "sleep_gain", gain: gain), on: Core.player)
                }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    func applyPlayback() async {
        let _: Nothing? = try? await Core.call(Command(cmd: "configure", settings: playback), on: Core.player)
    }

    func importAudio(_ urls: [URL]) async throws {
        try FileManager.default.createDirectory(at: Self.audio, withIntermediateDirectories: true)
        let sidecars = urls.filter { $0.pathExtension.lowercased() == "lrc" }
        for url in urls where url.pathExtension.lowercased() != "lrc" {
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            let name = UUID().uuidString + "." + url.pathExtension
            let dest = Self.audio.appending(path: name)
            try FileManager.default.copyItem(at: url, to: dest)
            if let sidecar = sidecars.first(where: { $0.deletingPathExtension().lastPathComponent == url.deletingPathExtension().lastPathComponent }) {
                let sidecarAccess = sidecar.startAccessingSecurityScopedResource()
                defer { if sidecarAccess { sidecar.stopAccessingSecurityScopedResource() } }
                try? FileManager.default.copyItem(at: sidecar, to: dest.deletingPathExtension().appendingPathExtension("lrc"))
            }
            let asset = AVURLAsset(url: dest)
            let duration = try? await asset.load(.duration)
            let metadata = (try? await asset.load(.commonMetadata)) ?? []
            func value(_ key: AVMetadataKey) async -> String? {
                guard let item = AVMetadataItem.metadataItems(from: metadata, filteredByIdentifier: .init(rawValue: "common/" + key.rawValue)).first else { return nil }
                return try? await item.load(.stringValue)
            }
            let title = await value(.commonKeyTitle) ?? url.deletingPathExtension().lastPathComponent
            let artist = await value(.commonKeyArtist) ?? "Unknown artist"
            let album = await value(.commonKeyAlbumName)
            let seconds = duration?.seconds ?? 0
            let track = Track(videoId: "local:" + name, title: title, artists: [ArtistRef(name: artist)],
                              album: album.map { AlbumRef(name: $0) }, durationSec: seconds.isFinite && seconds > 0 ? Int(seconds) : nil,
                              explicit: false, localPath: dest.path)
            files.insert(track, at: 0)
            save()
        }
    }
    func removeFile(_ track: Track) {
        guard let path = track.localPath else { return }
        try? FileManager.default.removeItem(atPath: path)
        try? FileManager.default.removeItem(at: URL(fileURLWithPath: path).deletingPathExtension().appendingPathExtension("lrc"))
        files.removeAll { $0.videoId == track.videoId }
        for i in playlists.indices { playlists[i].tracks.removeAll { $0.videoId == track.videoId } }
        save()
    }
}

/// Shared appearance for every destination in the Library.
struct LibraryRowLabel: View {
    var title: String
    var icon: String

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 14) {
                Image(systemName: icon).foregroundStyle(.accent).frame(width: 30)
                Text(title)
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.tertiary)
            }
            .font(.title3)
            .frame(height: 50)
            Divider().padding(.leading, 44)
        }
        .contentShape(.rect)
    }
}

struct MobileLibraryLinks: View {
    var body: some View {
        Group {
            link("Anora Playlists", "music.note.list", .ownPlaylists)
            link("YouTube Music Playlists", "play.circle", .accountPlaylists(.youtube))
            link("Spotify Playlists", "waveform.circle", .accountPlaylists(.spotify))
            link("Downloads", "arrow.down.circle", .downloads)
            link("Local Files", "folder", .localFiles)
            link("Shared Files", "desktopcomputer", .shared)
            link("Navidrome", "server.rack", .navidrome)
            link("Listening History", "clock", .history)
            link("Wrapped", "sparkles", .wrapped)
        }
    }

    private func link(_ title: String, _ icon: String, _ route: Route) -> some View {
        NavigationLink(value: route) {
            LibraryRowLabel(title: title, icon: icon)
        }
        .buttonStyle(.plain)
    }
}

struct PersonalPlaylistsView: View {
    @Environment(Library.self) private var library
    @State private var creating = false
    @State private var name = ""
    var body: some View {
        List {
            ForEach(library.mobile.playlists) { list in
                NavigationLink(value: Route.ownPlaylist(list.id)) {
                    Label(list.name, systemImage: "music.note.list")
                }
            }
            .onDelete { offsets in
                let ids = offsets.map { library.mobile.playlists[$0].id }
                for id in ids { library.mobile.delete(id) }
            }
        }
        .navigationTitle("Anora Playlists")
        .toolbar { Button("New Playlist", systemImage: "plus") { name = ""; creating = true } }
        .alert("New Playlist", isPresented: $creating) {
            TextField("Name", text: $name)
            Button("Create") { library.mobile.create(name) }
            Button("Cancel", role: .cancel) {}
        }
    }
}

struct PersonalPlaylistView: View {
    var id: UUID
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var renaming = false
    @State private var name = ""
    var body: some View {
        if let list = library.mobile.playlists.first(where: { $0.id == id }) {
            let source = QueueSource(title: list.name, kind: "playlist", id: id.uuidString)
            List {
                PlayButtons(tracks: list.tracks, source: source)
                ForEach(Array(list.tracks.enumerated()), id: \.offset) { index, track in
                    TrackRow(track: track) { player.play(list.tracks, from: index, source: source) }
                }
                .onDelete { library.mobile.remove($0, from: id) }
                .onMove { library.mobile.move($0, to: $1, in: id) }
            }
            .navigationTitle(list.name)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { EditButton() }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Rename", systemImage: "pencil") { name = list.name; renaming = true }
                }
            }
            .alert("Rename Playlist", isPresented: $renaming) {
                TextField("Name", text: $name)
                Button("Save") { library.mobile.rename(id, to: name) }
                Button("Cancel", role: .cancel) {}
            }
        }
    }
}

/// The songs the computer shares while Start Sharing is on there.
struct SharedFilesView: View {
    @Environment(Player.self) private var player

    var body: some View {
        let source = QueueSource(title: "Shared Files", kind: "library")
        Loading { try await Core.page(Command(cmd: "shared")) as [Track] } content: { tracks in
            List {
                PlayButtons(tracks: tracks, source: source)
                ForEach(Array(tracks.enumerated()), id: \.offset) { i, track in
                    TrackRow(track: track) { player.play(tracks, from: i, source: source) }
                }
            }
            .overlay {
                if tracks.isEmpty { ContentUnavailableView("No Songs", systemImage: "desktopcomputer", description: Text("On This Computer has no songs yet. Add a folder there first.")) }
            }
        }
        .navigationTitle("Shared Files")
    }
}

struct HistoryView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var confirm = false

    var body: some View {
        let tracks = library.mobile.listens.map(\.track)
        let source = QueueSource(title: "History", kind: "library")
        List {
            PlayButtons(tracks: tracks, source: source)
            ForEach(Array(tracks.enumerated()), id: \.offset) { _, track in
                TrackRow(track: track) { player.play(tracks, from: tracks.firstIndex(of: track) ?? 0, source: source) }
            }
        }
        .navigationTitle("History")
        .toolbar { Button("Clear", role: .destructive) { confirm = true } }
        .confirmationDialog("Clear listening history?", isPresented: $confirm, titleVisibility: .visible) {
            Button("Clear History", role: .destructive) { library.mobile.clearHistory() }
        }
    }
}

struct WrappedView: View {
    @Environment(Library.self) private var library
    private static func longestStreak(_ days: [Date], calendar: Calendar) -> Int {
        var longest = 0
        var streak = 0
        var previous: Date?
        for day in days {
            if let previous, calendar.date(byAdding: .day, value: 1, to: previous) == day { streak += 1 }
            else { streak = 1 }
            longest = max(longest, streak)
            previous = day
        }
        return longest
    }
    var body: some View {
        let year = Calendar.current.component(.year, from: .now)
        let listens = library.mobile.listens.filter { Calendar.current.component(.year, from: $0.date) == year }
        let artists = Dictionary(grouping: listens, by: { $0.track.artistLine }).mapValues(\.count).sorted { $0.value > $1.value }
        let songs = Dictionary(grouping: listens, by: { $0.track.videoId }).values.sorted { $0.count > $1.count }
        let albums = Dictionary(grouping: listens.filter { $0.track.album != nil }, by: { $0.track.album?.name ?? "" })
            .mapValues(\.count).sorted { $0.value > $1.value }
        let calendar = Calendar.current
        let months = Dictionary(grouping: listens, by: { calendar.component(.month, from: $0.date) })
            .mapValues(\.count).sorted { $0.value > $1.value }
        let days = Set(listens.map { calendar.startOfDay(for: $0.date) }).sorted()
        let longest = Self.longestStreak(days, calendar: calendar)
        List {
            Section("Your year in music") {
                LabeledContent("Plays", value: "\(listens.count)")
                LabeledContent("Estimated minutes", value: "\(listens.compactMap { $0.track.durationSec }.reduce(0, +) / 60)")
                LabeledContent("Longest streak", value: "\(longest) days")
                if let month = months.first, (1...12).contains(month.key) {
                    LabeledContent("Biggest month", value: calendar.monthSymbols[month.key - 1])
                }
            }
            Section("Top Albums") {
                ForEach(albums.prefix(10), id: \.key) { album in
                    LabeledContent(album.key, value: "\(album.value) plays")
                }
            }
            Section("Top Artists") {
                ForEach(artists.prefix(10), id: \.key) { artist in LabeledContent(artist.key, value: "\(artist.value) plays") }
            }
            Section("Top Songs") {
                ForEach(Array(songs.prefix(10).enumerated()), id: \.offset) { _, group in
                    if let track = group.first?.track { LabeledContent(track.title, value: "\(group.count) plays") }
                }
                Button("Save Top Songs as Playlist") {
                    let name = "Wrapped \(year)"
                    library.mobile.create(name)
                    if let id = library.mobile.playlists.first?.id {
                        for group in songs.prefix(50) { if let track = group.first?.track { library.mobile.add(track, to: id) } }
                    }
                }
                .disabled(songs.isEmpty)
            }
        }
        .navigationTitle("Wrapped \(year)")
    }
}

struct MobileSettingsView: View {
    @Environment(Library.self) private var library
    @State private var sleepMinutes = 30
    @State private var new: NewVersion?
    @Environment(Player.self) private var player
    var body: some View {
        @Bindable var store = library.mobile
        Form {
            Section {
                if let new { Link("Anora \(new.name) Is Available", destination: new.page) }
                LabeledContent("Version", value: NewVersion.current)
                Link(destination: anoraDiscord) {
                    Text("Discord")
                    Text("Report bugs, ask for features and hear about new versions")
                }
            }
            .task { new = await NewVersion.find() }
            Section("Accounts") {
                NavigationLink("YouTube Music, Spotify, Last.fm and ListenBrainz", value: Route.signIn)
            }
            GeneralSettings()
            Section("Playback") {
                Toggle("Normalize Volume", isOn: $store.playback.normalize)
                Toggle("Skip Silence", isOn: $store.playback.skipSilence)
                Toggle("Keep Pitch", isOn: $store.playback.keepPitch)
                LabeledContent("Speed", value: store.playback.speed.formatted(.number.precision(.fractionLength(2))) + "×")
                Slider(value: $store.playback.speed, in: 0.5...2, step: 0.05)
                Toggle("Automix", isOn: $store.playback.automix)
                if store.playback.automix {
                    Picker("Blend Bars", selection: $store.playback.automixBars) {
                        ForEach([4, 8, 16, 32], id: \.self) { Text("\($0)").tag($0) }
                    }
                }
                LabeledContent("Crossfade", value: "\(Int(store.playback.crossfadeSec)) s")
                Slider(value: $store.playback.crossfadeSec, in: 0...12, step: 1)
            }
            Section("Equalizer") {
                Toggle("Enable Equalizer", isOn: $store.playback.equalizer.enabled)
                if store.playback.equalizer.enabled {
                    Menu("Equalizer Preset") {
                        ForEach(EQChoices.all, id: \.name) { preset in
                            Button(preset.name) { store.playback.equalizer.bandsDb = preset.bands }
                        }
                    }
                    ForEach(0..<10) { i in
                        let hz = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]
                        LabeledContent("\(hz[i]) Hz", value: store.playback.equalizer.bandsDb[i].formatted(.number.precision(.fractionLength(1))) + " dB")
                        Slider(value: $store.playback.equalizer.bandsDb[i], in: -12...12, step: 0.5)
                    }
                    LabeledContent("Preamp", value: "\(Int(store.playback.equalizer.preampDb)) dB")
                    Slider(value: $store.playback.equalizer.preampDb, in: -12...12, step: 1)
                }
            }
            Section("Sleep Timer") {
                Stepper("\(sleepMinutes) minutes", value: $sleepMinutes, in: 5...240, step: 5)
                Button("Start Timer") { store.startSleep(minutes: sleepMinutes, player: player) }
                if let sleepEnd = store.sleepEnd {
                    Text(sleepEnd, style: .timer)
                    Button("Cancel Timer") { store.cancelSleep() }
                }
            }
            Section("Lyrics") {
                Toggle("Show Lyrics", isOn: $store.choices.showLyrics)
                if store.choices.showLyrics {
                    Picker("Text Size", selection: $store.choices.lyricsSize) {
                        ForEach(["small", "medium", "large"], id: \.self) { Text($0.capitalized).tag($0) }
                    }
                    Toggle("Dim Inactive Lines", isOn: $store.choices.dimLyrics)
                    Picker(selection: Binding { store.choices.lyricsStyle ?? "bounce" } set: { store.choices.lyricsStyle = $0 }) {
                        ForEach(["bounce", "slide"], id: \.self) { Text($0.capitalized).tag($0) }
                    } label: {
                        Text("Word Style")
                        Text("In word-by-word lyrics, Bounce lifts each word a little as it's sung. Slide only lights it up.")
                    }
                    if store.choices.lyricsStyle != "slide" {
                        Toggle(isOn: $store.choices.letters) {
                            Text("Letter-by-Letter Lyrics")
                            Text("Each letter rises by itself, instead of the whole word at once.")
                        }
                    }
                    Toggle(isOn: Binding { store.choices.guessWords ?? true } set: { store.choices.guessWords = $0 }) {
                        Text("Simulated Word Sync")
                        Text("When a song's lyrics are only timed line by line, light the words one after another anyway. Off lights the whole line at once.")
                    }
                    Toggle(isOn: $store.preferSyllables) {
                        Text("Prefer Word-by-Word Lyrics")
                        Text("Look through every source for lyrics timed word by word before taking ones timed line by line. Off takes the first source that has any, in your order.")
                    }
                    NavigationLink("Lyric Sources", value: Route.lyricSources)
                }
            }
            Section {
                Toggle("Artwork in Downloads", isOn: $store.choices.embedArtwork)
                Toggle("Lyrics in Downloads", isOn: $store.choices.embedLyrics)
                Toggle(isOn: $store.choices.ownFiles) {
                    Text("Play My Own Files")
                    Text("When a song is also in your music folders, play that file instead.")
                }
                NavigationLink("Music Folders", value: Route.localFiles)
                NavigationLink("Edited Songs", value: Route.editedSongs)
            } header: {
                Text("Downloads & Files")
            } footer: {
                Text("Songs come from YouTube Music as AAC at 128 kbps, the only quality it offers.")
            }
            Section("Privacy") {
                Toggle("Private Session", isOn: $store.privateSession)
                Text("Private plays are left out of your listening history, Last.fm and ListenBrainz.").font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Settings")
        .onChange(of: store.playback) { _, _ in Task { await store.applyPlayback() } }
    }

}

struct LyricSourcesView: View {
    @Environment(Library.self) private var library
    var body: some View {
        @Bindable var store = library.mobile
        List {
            ForEach(store.lyricOrder, id: \.self) { id in
                let name = MobileStore.lyricProviders.first { $0.0 == id }?.1 ?? id
                Toggle(name, isOn: Binding {
                    !store.disabledLyrics.contains(id)
                } set: { enabled in
                    if enabled { store.disabledLyrics.remove(id) } else { store.disabledLyrics.insert(id) }
                })
            }
            .onMove { store.lyricOrder.move(fromOffsets: $0, toOffset: $1) }
        }
        .navigationTitle("Lyric Sources")
        .toolbar { EditButton() }
    }
}

struct TrackEditRequest: Identifiable {
    var track: Track
    var id: String { track.videoId }
}

struct EditTrackView: View {
    @Environment(Library.self) private var library
    @Environment(Player.self) private var player
    @Environment(\.dismiss) private var dismiss
    let original: Track
    @State private var title: String
    @State private var artists: String
    @State private var album: String

    init(track: Track) {
        original = track
        _title = State(initialValue: track.title)
        _artists = State(initialValue: track.artists.map(\.name).joined(separator: ", "))
        _album = State(initialValue: track.album?.name ?? "")
    }

    var body: some View {
        NavigationStack {
            Form {
                TextField("Title", text: $title)
                TextField("Artists, separated by commas", text: $artists)
                TextField("Album", text: $album)
            }
            .navigationTitle("Edit Song Info")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        var track = original
                        track.title = title.trimmingCharacters(in: .whitespacesAndNewlines)
                        let names = artists.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
                        track.artists = names.map { name in
                            original.artists.first(where: { $0.name == name }) ?? ArtistRef(name: name)
                        }
                        let name = album.trimmingCharacters(in: .whitespacesAndNewlines)
                        track.album = name.isEmpty ? nil : AlbumRef(name: name, id: original.album?.name == name ? original.album?.id : nil)
                        library.mobile.saveEdit(track)
                        if player.track?.videoId == track.videoId { player.reloadLyrics() }
                        dismiss()
                    }
                    .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }
}

struct EditedSongsView: View {
    @Environment(Library.self) private var library
    @State private var editing: TrackEditRequest?
    var body: some View {
        List {
            ForEach(library.mobile.edits.values.sorted { $0.title < $1.title }, id: \.videoId) { track in
                HStack {
                    Button { editing = TrackEditRequest(track: track) } label: {
                        VStack(alignment: .leading) {
                            Text(track.title)
                            Text(track.artistLine).font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                    Spacer()
                    Button("Revert", role: .destructive) { library.mobile.revertEdit(track.videoId) }
                }
            }
        }
        .navigationTitle("Edited Songs")
        .sheet(item: $editing) { request in EditTrackView(track: request.track) }
    }
}

/// The same band gains as the desktop equalizer presets.
struct EQChoices {
    var name: String
    var bands: [Double]
    static let all: [Self] = [
        .init(name: "Flat", bands: Array(repeating: 0, count: 10)),
        .init(name: "Bass Booster", bands: [6, 5, 4, 2.5, 1, 0, 0, 0, 0, 0]),
        .init(name: "Treble Booster", bands: [0, 0, 0, 0, 0, 1, 2.5, 4, 5, 6]),
        .init(name: "Vocal Booster", bands: [-2, -2, -1, 1, 3, 3.5, 3, 1.5, 0, -1]),
        .init(name: "Rock", bands: [4.5, 3.5, 2, 0.5, -1, -0.5, 1, 2.5, 3.5, 4]),
        .init(name: "Pop", bands: [-1, 0, 1.5, 3, 3.5, 2.5, 1, 0, -0.5, -1]),
        .init(name: "Jazz", bands: [3, 2, 1, 1.5, -1, -1, 0, 1, 2, 3]),
        .init(name: "Classical", bands: [4, 3, 2, 1, -1, -1, 0, 2, 3, 3.5]),
        .init(name: "Electronic", bands: [4.5, 4, 1, 0, -2, 2, 1, 1.5, 4, 5]),
        .init(name: "Loudness", bands: [6, 4, 0, 0, -2, 0, -1, -5, 5, 1])
    ]
}
