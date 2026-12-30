import AppIntents
import SwiftUI
import WidgetKit

@main
struct AnoraWidgets: WidgetBundle {
    var body: some Widget {
        NowPlayingWidget()
        RecentWidget()
    }
}

// MARK: - Buttons
// iOS runs these in the app, where WidgetButtons.swift has the ones of the same name that do the work.

struct PlayPauseIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play or Pause"
    static let isDiscoverable = false
    func perform() async throws -> some IntentResult { .result() }
}

struct NextSongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Next Song"
    static let isDiscoverable = false
    func perform() async throws -> some IntentResult { .result() }
}

struct PreviousSongIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Previous Song"
    static let isDiscoverable = false
    func perform() async throws -> some IntentResult { .result() }
}

struct PlayRecentIntent: AudioPlaybackIntent {
    static let title: LocalizedStringResource = "Play a Recent Song"
    static let isDiscoverable = false
    @Parameter(title: "Song") var id: String
    init() {}
    init(_ id: String) { self.id = id }
    func perform() async throws -> some IntentResult { .result() }
}

// MARK: - What they show

struct Moment: TimelineEntry {
    var date = Date.now
    var state: WidgetState
}

/// The app asks for a new look whenever something changes, so none is planned ahead.
struct Feed: TimelineProvider {
    func placeholder(in context: Context) -> Moment { Moment(state: WidgetState()) }
    func getSnapshot(in context: Context, completion: @escaping (Moment) -> Void) { WidgetState.read { completion(Moment(state: $0)) } }
    func getTimeline(in context: Context, completion: @escaping (Timeline<Moment>) -> Void) {
        WidgetState.read { completion(Timeline(entries: [Moment(state: $0)], policy: .never)) }
    }
}

private let accent = Color(red: 0.98, green: 0.18, blue: 0.28)

private struct Cover: View {
    var data: Data?
    var radius: CGFloat = 8

    var body: some View {
        Color.gray.opacity(0.25)
            .overlay {
                if let image = data.flatMap(UIImage.init(data:)) {
                    Image(uiImage: image).resizable().widgetAccentedRenderingMode(.fullColor).scaledToFill()
                } else {
                    Image(systemName: "music.note").font(.title2).foregroundStyle(.secondary)
                }
            }
            .aspectRatio(1, contentMode: .fit)
            .clipShape(.rect(cornerRadius: radius, style: .continuous))
            .accessibilityHidden(true)
    }
}

struct NowPlayingWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "NowPlaying", provider: Feed()) { NowPlayingWidgetView(state: $0.state) }
            .configurationDisplayName("Now Playing")
            .description("The song that's playing, with its controls.")
            .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular])
    }
}

private struct NowPlayingWidgetView: View {
    @Environment(\.widgetFamily) private var family
    var state: WidgetState

    var body: some View {
        Group {
            switch family {
            case .accessoryRectangular: lockScreen
            case .systemMedium: medium
            default: small
            }
        }
        .containerBackground(.background, for: .widget)
    }

    private var title: String { state.song?.title ?? "Not Playing" }
    private var artist: String { state.song?.artist ?? "Open Anora to play music" }

    private var names: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(title).font(.subheadline.weight(.semibold)).lineLimit(1)
            Text(artist).font(.caption).foregroundStyle(.secondary).lineLimit(state.song == nil ? 2 : 1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var playPause: some View {
        Button(intent: PlayPauseIntent()) {
            Image(systemName: state.playing ? "pause.fill" : "play.fill").contentTransition(.symbolEffect(.replace)).frame(width: 36, height: 36)
        }
        .accessibilityLabel(state.playing ? "Pause" : "Play")
    }

    private var small: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top) {
                Cover(data: state.song?.cover)
                Spacer(minLength: 8)
                playPause.font(.title2).foregroundStyle(accent).widgetAccentable()
            }
            names
        }
        .buttonStyle(.plain)
    }

    private var medium: some View {
        HStack(spacing: 14) {
            Cover(data: state.song?.cover, radius: 10)
            VStack(alignment: .leading, spacing: 10) {
                names
                HStack(spacing: 18) {
                    Button(intent: PreviousSongIntent()) { Image(systemName: "backward.fill").frame(width: 36, height: 36) }
                        .accessibilityLabel("Previous Song")
                    playPause.font(.title)
                    Button(intent: NextSongIntent()) { Image(systemName: "forward.fill").frame(width: 36, height: 36) }
                        .accessibilityLabel("Next Song")
                }
                .font(.title3)
                .foregroundStyle(accent)
                .widgetAccentable()
            }
        }
        .buttonStyle(.plain)
    }

    private var lockScreen: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading) {
                Text(title).font(.headline).lineLimit(1).widgetAccentable()
                Text(artist).font(.caption).lineLimit(2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            playPause.font(.title3).buttonStyle(.plain)
        }
    }
}

struct RecentWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "Recent", provider: Feed()) { RecentWidgetView(songs: $0.state.recent) }
            .configurationDisplayName("Recently Played")
            .description("Tap a cover to play the song again.")
            .supportedFamilies([.systemMedium])
    }
}

private struct RecentWidgetView: View {
    var songs: [WidgetState.Song]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Recently Played").font(.subheadline.weight(.semibold))
            if songs.isEmpty {
                Text("Songs you play in Anora show up here.").font(.caption).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else {
                HStack(alignment: .top, spacing: 10) {
                    ForEach(songs) { song in
                        Button(intent: PlayRecentIntent(song.id)) {
                            VStack(alignment: .leading, spacing: 4) {
                                Cover(data: song.cover)
                                Text(song.title).font(.caption2).lineLimit(1)
                            }
                        }
                        .accessibilityLabel("Play \(song.title) by \(song.artist)")
                    }
                    // Fewer than four stay as small as four.
                    ForEach(songs.count..<4, id: \.self) { _ in Color.clear.aspectRatio(1, contentMode: .fit) }
                }
                .buttonStyle(.plain)
            }
        }
        .containerBackground(.background, for: .widget)
    }
}
