import AVKit
import MediaPlayer
import SwiftUI

struct NowPlayingView: View {
    private enum Panel { case none, lyrics, queue }

    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    @State private var panel = Panel.none
    @Namespace private var cover

    var body: some View {
        VStack(spacing: 0) {
            Button { dismiss() } label: {
                Capsule().fill(.white.opacity(0.4)).frame(width: 38, height: 5).frame(maxWidth: .infinity, minHeight: 28).contentShape(.rect)
            }
            .accessibilityLabel("Close")
            .accessibilityIdentifier("close-player")

            if panel == .none {
                Spacer(minLength: 0)
                Artwork(url: player.track?.thumbnail, size: 340, radius: 12)
                    .matchedGeometryEffect(id: "cover", in: cover)
                    .shadow(color: .black.opacity(0.35), radius: 24, y: 14)
                    // The cover steps back while the music is paused.
                    .scaleEffect(player.playing ? 1 : 0.78)
                    .animation(.spring(duration: 0.45, bounce: 0.3), value: player.playing)
                Spacer(minLength: 0)
                title(large: true).padding(.bottom, 18)
            } else {
                HStack(spacing: 12) {
                    Button { show(.none) } label: {
                        Artwork(url: player.track?.thumbnail, size: 64, radius: 8).matchedGeometryEffect(id: "cover", in: cover)
                    }
                    .accessibilityLabel("Show artwork")
                    title(large: false)
                }
                .padding(.vertical, 10)
                Group {
                    if panel == .lyrics { LyricsView() } else { QueueView() }
                }
                .frame(maxHeight: .infinity)
                .padding(.horizontal, -28)
                .transition(.opacity)
            }

            Scrubber()
            transport.padding(.vertical, 22)
            HStack(spacing: 12) {
                Image(systemName: "speaker.fill")
                VolumeSlider().frame(height: 24)
                Image(systemName: "speaker.wave.3.fill")
            }
            .font(.caption)
            .foregroundStyle(.white.opacity(0.6))
            bottom.padding(.top, 22)
        }
        .padding(.horizontal, 28)
        .padding(.bottom, 10)
        .buttonStyle(.plain)
        .foregroundStyle(.white)
        .background { Backdrop(url: player.track?.thumbnail) }
        .environment(\.colorScheme, .dark)
    }

    private func show(_ new: Panel) {
        withAnimation(.spring(duration: 0.4)) { panel = panel == new ? .none : new }
    }

    private func title(large: Bool) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(player.track?.title ?? "Not Playing").font(large ? .title3.bold() : .headline)
                Text(player.track?.artistLine ?? "").font(large ? .title3 : .subheadline).opacity(0.65)
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            if let track = player.track {
                let saved = library.has(track)
                Button(saved ? "Remove from Library" : "Add to Library", systemImage: saved ? "star.fill" : "star") { library.toggle(track) }
                    .modifier(RoundGlass())
                Menu { TrackMenu(track: track) } label: { Label("More", systemImage: "ellipsis").modifier(RoundGlass()) }
            }
        }
    }

    private var transport: some View {
        HStack {
            Spacer()
            Button("Back", systemImage: "backward.fill", action: player.back).font(.system(size: 32))
            Spacer()
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill", action: player.toggle)
                .font(.system(size: 46))
                .contentTransition(.symbolEffect(.replace))
                .frame(width: 64, height: 54)
                .accessibilityIdentifier("play-pause")
            Spacer()
            Button("Next", systemImage: "forward.fill", action: player.next).font(.system(size: 32))
            Spacer()
        }
        .labelStyle(.iconOnly)
    }

    private var bottom: some View {
        HStack {
            Spacer()
            toggle("Lyrics", "quote.bubble", .lyrics)
            Spacer()
            RoutePicker().frame(width: 44, height: 44).accessibilityLabel("AirPlay")
            Spacer()
            toggle("Queue", "list.bullet", .queue)
            Spacer()
        }
    }

    private func toggle(_ name: String, _ icon: String, _ which: Panel) -> some View {
        Button { show(which) } label: {
            Image(systemName: icon)
                .font(.title3)
                .frame(width: 44, height: 44)
                .background(.white.opacity(panel == which ? 0.25 : 0), in: .circle)
                .contentShape(.circle)
        }
        .accessibilityLabel(name)
        .accessibilityAddTraits(panel == which ? .isSelected : [])
    }
}

private struct RoundGlass: ViewModifier {
    func body(content: Content) -> some View {
        content.labelStyle(.iconOnly).font(.body.weight(.semibold)).frame(width: 34, height: 34).glassEffect(.regular.interactive(), in: .circle)
    }
}

/// The cover, blown up and blurred until only its colours are left.
private struct Backdrop: View {
    var url: String?

    var body: some View {
        Picture(url: url, pixels: 120)
            .scaleEffect(1.8)
            .blur(radius: 70, opaque: true)
            .saturation(1.4)
            .overlay(.black.opacity(0.35))
            .animation(.easeInOut(duration: 0.8), value: url)
            .ignoresSafeArea()
    }
}

private struct Scrubber: View {
    @Environment(Player.self) private var player
    @State private var dragged: Double?
    /// Where the song was when the drag began.
    @State private var start = 0.0
    @State private var width: CGFloat = 1

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.2)) { context in
            let duration = max(player.duration, 1)
            let position = dragged ?? player.position(at: context.date)
            VStack(spacing: 7) {
                Capsule()
                    .fill(.white.opacity(0.25))
                    .overlay(alignment: .leading) {
                        Rectangle().fill(.white.opacity(dragged == nil ? 0.7 : 1)).frame(width: width * min(1, position / duration))
                    }
                    .clipShape(.capsule)
                    .frame(height: dragged == nil ? 7 : 13)
                    .frame(height: 22)
                    .contentShape(.rect)
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = max(1, $0) }
                    .gesture(DragGesture(minimumDistance: 1).onChanged { drag in
                        // Moves from where it was, as Apple's does: touching the bar alone doesn't jump.
                        if dragged == nil { start = player.position() }
                        dragged = min(max(0, start + drag.translation.width / width * duration), duration)
                    }.onEnded { _ in
                        if let dragged { player.seek(to: dragged) }
                        dragged = nil
                    })
                HStack {
                    Text(time(position))
                    Spacer()
                    Text("-" + time(max(0, player.duration - position)))
                }
                .font(.caption.weight(.medium))
                .monospacedDigit()
                .opacity(0.6)
            }
            .animation(.spring(duration: 0.25), value: dragged == nil)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Position")
            .accessibilityValue("\(time(position)) of \(time(player.duration))")
            .accessibilityAdjustableAction { player.seek(to: min(max(0, position + ($0 == .increment ? 15 : -15)), duration)) }
        }
    }

    private func time(_ seconds: Double) -> String {
        Duration.seconds(seconds.rounded(.down)).formatted(seconds >= 3600 ? .time(pattern: .hourMinuteSecond) : .time(pattern: .minuteSecond))
    }
}

/// The phone's own volume: apps may only change it through this control.
private struct VolumeSlider: UIViewRepresentable {
    func makeUIView(context: Context) -> MPVolumeView {
        let view = MPVolumeView()
        view.tintColor = UIColor(white: 1, alpha: 0.7)
        return view
    }

    func updateUIView(_ view: MPVolumeView, context: Context) {}
}

private struct RoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let view = AVRoutePickerView()
        view.tintColor = .white
        view.activeTintColor = .white
        return view
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
}

// MARK: - Lyrics

struct LyricsView: View {
    @Environment(Player.self) private var player
    @State private var current: Int?
    /// While the listener scrolls, the lyrics hold still and lose their blur.
    @State private var browsingUntil = Date.distantPast

    var body: some View {
        if let lyrics = player.lyrics {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 26) {
                        ForEach(Array(lyrics.lines.enumerated()), id: \.offset) { i, line in
                            Button { player.seek(to: line.start / 1000) } label: { LineView(line: line, active: !lyrics.synced || i == current) }
                                .buttonStyle(.plain)
                                .disabled(!lyrics.synced)
                                .blur(radius: blur(i, lyrics))
                                .id(i)
                        }
                        Text("Lyrics from \(lyrics.label)").font(.footnote).opacity(0.5)
                    }
                    .padding(.horizontal, 28)
                    .padding(.vertical, 40)
                }
                .scrollIndicators(.hidden)
                .mask(LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.08), .init(color: .black, location: 0.9), .init(color: .clear, location: 1)],
                                     startPoint: .top, endPoint: .bottom))
                .onScrollPhaseChange { _, phase in if phase == .interacting { browsingUntil = .now + 4 } }
                .task(id: player.track?.videoId) {
                    guard lyrics.synced else { return }
                    while !Task.isCancelled {
                        let now = player.position() * 1000
                        let new = lyrics.lines.lastIndex { $0.start <= now }
                        if new != current {
                            withAnimation(.spring(duration: 0.5)) {
                                current = new
                                if browsingUntil < .now { scroll.scrollTo(new ?? 0, anchor: UnitPoint(x: 0, y: 0.25)) }
                            }
                        }
                        try? await Task.sleep(for: .milliseconds(50))
                    }
                }
            }
            .accessibilityIdentifier("lyrics")
        } else if player.lyricsLoading {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ContentUnavailableView("No Lyrics", systemImage: "quote.bubble", description: Text("Nobody has written down this song's words yet."))
        }
    }

    private func blur(_ i: Int, _ lyrics: Lyrics) -> CGFloat {
        guard lyrics.synced, browsingUntil < .now else { return 0 }
        return min(4, CGFloat(abs(i - (current ?? 0))) * 0.9)
    }
}

private struct LineView: View {
    var line: LyricLine
    var active: Bool
    @Environment(Player.self) private var player

    var body: some View {
        VStack(alignment: line.trailing ? .trailing : .leading, spacing: 6) {
            if line.text.isEmpty {
                Image(systemName: "ellipsis").symbolEffect(.variableColor.iterative, isActive: active).accessibilityLabel("Instrumental")
            } else if active, !line.words.isEmpty {
                TimelineView(.animation) { context in
                    let now = player.position(at: context.date) * 1000
                    FlowLayout(spacing: 8, trailing: line.trailing) {
                        ForEach(Array(line.words.enumerated()), id: \.offset) { WordView(word: $1, now: now) }
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(line.text)
            } else {
                Text(line.text)
            }
            if let background = line.background { Text(background).font(.title3.bold()).opacity(0.7) }
        }
        .font(.system(size: 32, weight: .bold))
        .multilineTextAlignment(line.trailing ? .trailing : .leading)
        .frame(maxWidth: .infinity, alignment: line.trailing ? .trailing : .leading)
        .opacity(active ? 1 : 0.35)
        .contentShape(.rect)
    }
}

/// One word, filling from left to right while it's sung.
private struct WordView: View {
    var word: LyricWord
    var now: Double

    var body: some View {
        let sung = min(1, max(0, (now - word.start) / max(1, word.end - word.start)))
        let text = Text(word.text.trimmingCharacters(in: .whitespaces))
        text.opacity(0.35)
            .overlay {
                text.mask {
                    // A soft edge a fifth of the word wide.
                    LinearGradient(stops: [.init(color: .black, location: sung * 1.2 - 0.2), .init(color: .clear, location: sung * 1.2)], startPoint: .leading, endPoint: .trailing)
                }
            }
            .offset(y: sung > 0 ? -2 : 0)
            .animation(.easeOut(duration: 0.3), value: sung > 0)
    }
}

/// Words side by side, wrapped like text.
private struct FlowLayout: Layout {
    var spacing: CGFloat
    var trailing: Bool

    private func rows(_ width: CGFloat, _ views: Subviews) -> [(range: Range<Int>, size: CGSize)] {
        var rows: [(range: Range<Int>, size: CGSize)] = []
        for i in views.indices {
            let size = views[i].sizeThatFits(ProposedViewSize(width: width, height: nil))
            if let last = rows.last, last.size.width + spacing + size.width <= width {
                rows[rows.count - 1] = (last.range.lowerBound..<i + 1, CGSize(width: last.size.width + spacing + size.width, height: max(last.size.height, size.height)))
            } else {
                rows.append((i..<i + 1, size))
            }
        }
        return rows
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = rows(proposal.width ?? .infinity, subviews)
        return CGSize(width: proposal.width ?? rows.map(\.size.width).max() ?? 0, height: rows.map(\.size.height).reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in rows(bounds.width, subviews) {
            var x = trailing ? bounds.maxX - row.size.width : bounds.minX
            for i in row.range {
                let size = subviews[i].sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
                subviews[i].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.size.height
        }
    }
}

// MARK: - Queue

struct QueueView: View {
    @Environment(Player.self) private var player

    var body: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                mode("Shuffle", "shuffle", player.state.shuffle, player.toggleShuffle)
                mode("Repeat", player.state.repeat == "one" ? "repeat.1" : "repeat", player.state.repeat != "off", player.cycleRepeat)
                mode("AutoPlay", "infinity", player.state.autoplay, player.toggleAutoplay)
            }
            .padding(.horizontal, 28)
            List {
                if !player.history.isEmpty {
                    Section {
                        ForEach(player.history.suffix(20)) { row($0) }
                    } header: {
                        Text("History").font(.headline).foregroundStyle(.white).textCase(nil).padding(.leading, 12)
                    }
                    .listRowBackground(Color.clear)
                }
                Section {
                    ForEach(player.upcoming) { row($0, movable: true) }
                        .onMove { from, to in if let first = from.first { player.move(first, to: to) } }
                        .onDelete { $0.map { player.upcoming[$0] }.forEach(player.remove) }
                } header: {
                    VStack(alignment: .leading) {
                        Text("Continue Playing").font(.headline).foregroundStyle(.white)
                        if let from = player.upcoming.first?.source?.title { Text("From \(from)").font(.footnote) }
                    }
                    .textCase(nil)
                    .padding(.leading, 12)
                }
                .listRowBackground(Color.clear)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .defaultScrollAnchor(.top)
            .accessibilityIdentifier("queue")
        }
    }

    private func mode(_ name: String, _ icon: String, _ on: Bool, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.body.weight(.semibold))
                .frame(maxWidth: .infinity, minHeight: 36)
                .foregroundStyle(on ? .black : .white)
                .background(.white.opacity(on ? 0.85 : 0.15), in: .capsule)
        }
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func row(_ entry: QueueEntry, movable: Bool = false) -> some View {
        Button { player.jump(to: entry) } label: {
            HStack(spacing: 12) {
                Artwork(url: entry.track.thumbnail, size: 46, radius: 6)
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.track.title)
                    Text(entry.track.artistLine).font(.footnote).opacity(0.65)
                }
                .lineLimit(1)
                Spacer(minLength: 0)
                if movable { Image(systemName: "line.3.horizontal").opacity(0.5).accessibilityHidden(true) }
            }
            .contentShape(.rect)
        }
        .listRowSeparatorTint(.white.opacity(0.15))
        .listRowInsets(EdgeInsets(top: 6, leading: 28, bottom: 6, trailing: 28))
    }
}
