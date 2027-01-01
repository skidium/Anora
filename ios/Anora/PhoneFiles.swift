import SwiftUI
import UniformTypeIdentifiers

/// The listener's choices, kept with the rest of the phone's own data.
/// Fields added later must be optional: one that is missing would throw away the whole saved file.
struct Choices: Codable, Equatable {
    struct Folder: Codable, Equatable {
        var name: String
        var bookmark: Data
    }

    /// "system", "light" or "dark".
    var theme = "system"
    /// Empty for the phone's own.
    var language = ""
    var region = ""
    var hideExplicit = false
    var artistArt = "apple-music"
    /// "you-tube-music" (default) or "spotify" for Home and Search.
    var catalogue: String?
    var favouritesOnYoutube = true
    var ownFiles = false
    var embedArtwork = true
    var embedLyrics = true
    var showLyrics = true
    /// "small", "medium" or "large".
    var lyricsSize = "medium"
    var dimLyrics = true
    var letters = false
    /// "bounce" (or nothing chosen yet) or "slide".
    var lyricsStyle: String?
    /// Lines without word times are swept through anyway, unless turned off.
    var guessWords: Bool?
    /// The player's cover from edge to edge, melting into the backdrop.
    var immersive: Bool?
    /// Immersive only for songs whose cover moves.
    var immersiveMoving: Bool?
    /// Covers that move, where Apple Music has one.
    var movingCovers: Bool?
    var lastfm = true
    var listenbrainz = true
    var nowPlaying = true
    var folders: [Folder] = []
    var localSort = "artist"

    var scheme: ColorScheme? { theme == "light" ? .light : theme == "dark" ? .dark : nil }
}

/// The parts of the shared settings a phone sets (crates/mobile `Options`).
struct Options: Encodable {
    struct Content: Encodable { var hideExplicit: Bool; var artistArt: String; var catalogue: String }
    struct Shelves: Encodable { var folders: [String]; var localEverywhere: Bool; var favouritesOnYoutube: Bool; var localSort: String }
    struct Words: Encodable { var providers: [String]; var disabled: [String]; var preferSyllables: Bool }
    struct Scrobble: Encodable { var lastfmEnabled: Bool; var listenbrainzEnabled: Bool; var sendNowPlaying: Bool }
    struct Downloads: Encodable { var folder: String; var embedArtwork: Bool; var embedLyrics: Bool }
    var content: Content
    var library: Shelves
    var lyrics: Words
    var scrobble: Scrobble
    var downloads: Downloads
}

struct Notice: Equatable {
    var title: String
    var text: String
}

/// The songs on the phone: those downloaded with Anora, and those in the folders the listener chose.
@MainActor @Observable
final class PhoneFiles {
    /// A song on its way to the phone.
    struct Coming: Decodable, Identifiable {
        struct Progress: Decodable {
            var state: String
            var problem: String?

            private enum Keys: String, CodingKey { case state, detail }
            init(from decoder: Decoder) throws {
                let box = try decoder.container(keyedBy: Keys.self)
                state = try box.decode(String.self, forKey: .state)
                // While it runs the detail is how far it is, a number.
                problem = try? box.decode(String.self, forKey: .detail)
            }
        }

        var track: Track
        var progress: Progress
        var id: String { track.videoId }
        var failed: Bool { progress.state == "failed" }
        var text: String {
            switch progress.state {
            case "waiting": "Waiting"
            case "failed": progress.problem ?? "Couldn't download"
            default: "Downloading"
            }
        }
    }

    private struct List: Decodable {
        var downloads: [Track]
        var files: [Track]
        var scanning: Bool
        var coming: [Coming]
    }

    private(set) var downloads: [Track] = []
    private(set) var files: [Track] = []
    private(set) var coming: [Coming] = []
    private(set) var scanning = false
    /// Shown once as an alert.
    var notice: Notice?

    static let folder = URL.documentsDirectory.appending(path: "Downloads", directoryHint: .isDirectory)

    func load() async {
        guard let list: List = try? await Core.call(Command(cmd: "songs")) else { return }
        downloads = list.downloads
        files = list.files
        coming = list.coming
        scanning = list.scanning
    }

    func saved(_ id: String) -> Track? { downloads.first { $0.videoId == id } }

    // shortcut: iOS pauses downloads while Anora is closed and silent; use a background URLSession if long lists stop halfway
    func download(_ tracks: [Track]) {
        let new = tracks.filter { $0.playable && $0.onYouTube && saved($0.videoId) == nil }
        guard !new.isEmpty else {
            notice = Notice(title: "Nothing to Download", text: "These songs are already on this phone, or can't be downloaded.")
            return
        }
        act(Command(cmd: "download", tracks: new))
    }

    func scan() { act(Command(cmd: "scan")) }
    func cancel(_ id: String) { act(Command(cmd: "cancel_download", id: id)) }
    func delete(_ track: Track) { if let path = track.localPath { act(Command(cmd: "delete_song", path: path)) } }

    func act(_ command: Command) {
        Task {
            do { let _: Nothing? = try await Core.call(command) } catch { notice = Notice(title: "That Didn't Work", text: error.localizedDescription) }
            await load()
        }
    }
}

extension Track {
    /// A song on YouTube, not one of the phone's own files or another service's.
    var onYouTube: Bool { videoId.count == 11 && !videoId.contains(":") }
}

struct DownloadsView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library

    var body: some View {
        let phone = library.mobile.phone
        let source = QueueSource(title: "Downloads", kind: "library")
        List {
            if !phone.coming.isEmpty {
                Section("On Their Way") {
                    ForEach(phone.coming) { song in
                        HStack(spacing: 12) {
                            Artwork(url: song.track.thumbnail, size: 48, radius: 6)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(song.track.title).lineLimit(1)
                                Text(song.text).font(.footnote).foregroundStyle(song.failed ? .red : .secondary).lineLimit(2)
                            }
                            Spacer(minLength: 0)
                            if song.failed {
                                Button("Retry") { phone.act(Command(cmd: "download", tracks: [song.track])) }.foregroundStyle(.accent)
                            } else {
                                ProgressView()
                            }
                            Button("Cancel", systemImage: "xmark") { phone.cancel(song.id) }.labelStyle(.iconOnly).foregroundStyle(.secondary)
                        }
                        // Two buttons in one row: without this a tap on the row presses both.
                        .buttonStyle(.borderless)
                    }
                }
            }
            if !phone.downloads.isEmpty {
                PlayButtons(tracks: phone.downloads, source: source)
                ForEach(Array(phone.downloads.enumerated()), id: \.offset) { i, track in
                    TrackRow(track: track) { player.play(phone.downloads, from: i, source: source) }
                        .swipeActions { Button("Delete", role: .destructive) { phone.delete(track) } }
                }
            }
        }
        .listStyle(.plain)
        .overlay {
            if phone.coming.isEmpty, phone.downloads.isEmpty {
                ContentUnavailableView("No Downloads", systemImage: "arrow.down.circle", description: Text("Hold a song and choose Download to keep it on this phone."))
            }
        }
        .navigationTitle("Downloads")
        .task { await phone.load() }
    }
}

/// Songs brought in one by one, and those in the folders the listener chose.
struct LocalFilesView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var importing = false
    @State private var adding = false
    @State private var error: String?
    @State private var removing: Track?

    var body: some View {
        @Bindable var store = library.mobile
        let phone = store.phone
        let tracks = store.files + phone.files
        let source = QueueSource(title: "Local Files", kind: "library")
        List {
            Section {
                ForEach(store.choices.folders, id: \.bookmark) { folder in
                    Label(folder.name, systemImage: "folder")
                        .swipeActions { Button("Remove", role: .destructive) { store.choices.folders.removeAll { $0 == folder } } }
                }
                Button("Add Folder", systemImage: "folder.badge.plus") { adding = true }
                    .fileImporter(isPresented: $adding, allowedContentTypes: [.folder]) { result in
                        do { try store.addFolder(result.get()) } catch { self.error = error.localizedDescription }
                    }
                if !store.choices.folders.isEmpty {
                    Button(phone.scanning ? "Looking for Songs…" : "Scan Again", systemImage: "arrow.clockwise") { phone.scan() }.disabled(phone.scanning)
                    Picker("Sort By", selection: $store.choices.localSort) {
                        ForEach(["artist", "title", "album", "newest", "oldest"], id: \.self) { Text($0.capitalized).tag($0) }
                    }
                }
            } header: {
                Text("Music Folders")
            } footer: {
                Text("Songs in these folders stay where they are.")
            }
            Section {
                PlayButtons(tracks: tracks, source: source)
                ForEach(Array(tracks.enumerated()), id: \.offset) { i, track in
                    TrackRow(track: track) { player.play(tracks, from: i, source: source) }
                        .swipeActions { if i < store.files.count { Button("Delete", role: .destructive) { removing = track } } }
                }
            }
        }
        .confirmationDialog("Delete local audio?", isPresented: Binding { removing != nil } set: { if !$0 { removing = nil } }, titleVisibility: .visible) {
            Button("Delete Audio", role: .destructive) {
                if let removing { store.removeFile(removing) }
                removing = nil
            }
        }
        .navigationTitle("Local Files")
        .toolbar { Button("Import Audio", systemImage: "plus") { importing = true } }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.audio, UTType(filenameExtension: "lrc") ?? .plainText], allowsMultipleSelection: true) { result in
            Task {
                do { try await store.importAudio(result.get()) } catch { self.error = error.localizedDescription }
            }
        }
        .alert("That Didn't Work", isPresented: Binding { error != nil } set: { if !$0 { error = nil } }) {
            Button("OK") { error = nil }
        } message: { Text(error ?? "") }
        .task { await phone.load() }
    }
}

/// Theme, language, region and the like, in Settings.
struct GeneralSettings: View {
    @Environment(Library.self) private var library
    @State private var spotify = true

    var body: some View {
        @Bindable var store = library.mobile
        Section {
            Picker("Theme", selection: $store.choices.theme) {
                Text("Same as Phone").tag("system")
                Text("Light").tag("light")
                Text("Dark").tag("dark")
            }
            places("Language", Self.languages, $store.choices.language) { Locale.current.localizedString(forIdentifier: $0) }
            places("Region", Self.regions, $store.choices.region) { Locale.current.localizedString(forRegionCode: $0) }
            Toggle("Hide Explicit Content", isOn: $store.choices.hideExplicit)
            Picker("Catalogue", selection: Binding { store.choices.catalogue ?? "you-tube-music" } set: { store.choices.catalogue = $0 }) {
                Text("YouTube Music").tag("you-tube-music")
                Text("Spotify").tag("spotify")
            }
            if store.choices.catalogue == "spotify", !spotify {
                Text("Sign in to Spotify for its Home and Search. Falling back to YouTube Music until then.").font(.footnote).foregroundStyle(.secondary)
            }
            Picker("Artist Photos", selection: $store.choices.artistArt) {
                Text("Apple Music").tag("apple-music")
                Text("Spotify").tag("spotify")
                Text("YouTube Music").tag("you-tube-music")
                Text("Deezer").tag("deezer")
                Text("Yandex Music").tag("yandex-music")
            }
            if store.choices.artistArt == "spotify", !spotify {
                Text("Sign in to Spotify for these.").font(.footnote).foregroundStyle(.secondary)
            }
            Toggle(isOn: Binding { store.choices.immersive ?? false } set: { store.choices.immersive = $0 }) {
                Text("Immersive Background")
                Text("In the player, the cover fills the top of the screen and melts into the background.")
            }
            Toggle(isOn: Binding { store.choices.movingCovers ?? false } set: { store.choices.movingCovers = $0 }) {
                Text("Animated Covers")
                Text("Covers move in the player when Apple Music has a moving one. Each is a download of a few megabytes.")
            }
            if store.choices.immersive ?? false, store.choices.movingCovers ?? false {
                Toggle(isOn: Binding { store.choices.immersiveMoving ?? false } set: { store.choices.immersiveMoving = $0 }) {
                    Text("Immersive Only with Animated Covers")
                    Text("Songs without a moving cover show the normal player.")
                }
            }
        } header: {
            Text("General")
        } footer: {
            Text("The language and region decide what YouTube Music suggests.")
        }
        .task(id: "\(store.choices.artistArt) \(store.choices.catalogue ?? "")") {
            if (store.choices.artistArt == "spotify" || store.choices.catalogue == "spotify"), let logins: Logins = try? await Core.page(Command(cmd: "accounts")) { spotify = logins.spotify != nil }
        }
    }

    private func places(_ title: String, _ codes: [Substring], _ choice: Binding<String>, name: @escaping (String) -> String?) -> some View {
        let named = codes.map { code in (code: String(code), name: name(String(code)) ?? String(code)) }.sorted { $0.name.localizedCompare($1.name) == .orderedAscending }
        return Picker(title, selection: choice) {
            Text("Same as Phone").tag("")
            ForEach(named, id: \.code) { Text($0.name.localizedCapitalized).tag($0.code) }
        }
        .pickerStyle(.navigationLink)
    }

    /// Those YouTube Music knows, as on the desktop.
    private static let languages = "af am ar as az be bg bn bs ca cs da de el en en-GB en-IN en-US es es-419 es-US et eu fa fi fil fr fr-CA gl gu he hi hr hu hy id is it ja ka kk km kn ko ky lo lt lv mk ml mn mr ms my nb ne nl or pa pl pt-BR pt-PT ro ru si sk sl sq sr sr-Latn sv sw ta te th tr uk ur uz vi zh-CN zh-HK zh-TW zu".split(separator: " ")
    private static let regions = "AE AM AR AT AU AZ BA BD BE BG BH BO BR BY CA CH CL CO CR CY CZ DE DK DO DZ EC EE EG ES FI FR GB GE GH GR GT HK HN HR HU ID IE IL IN IQ IS IT JM JO JP KE KH KR KW KZ LA LB LI LK LT LU LV LY MA MD ME MK MT MX MY NG NI NL NO NP NZ OM PA PE PG PH PK PL PR PT PY QA RO RS RU SA SE SG SI SK SN SV TH TN TR TW TZ UA UG US UY VE VN YE ZA ZW".split(separator: " ")
}
