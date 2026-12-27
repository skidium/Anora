import SwiftUI

// Every number here is fitted to frames of the Apple Music recordings.

/// The playing song's name, and its artist and album. Under a finger they move
/// along, with the neighbouring song right behind them. A line that stays the same stays put.
struct SongName: View {
    enum Style { case large, compact, mini }

    var style: Style
    @Environment(Player.self) private var player
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var titles = Reel()
    @State private var artists = Reel()
    @State private var width: CGFloat = 1
    @State private var dragging = false
    /// Also turns false when the system takes the touch away.
    @GestureState private var held = false
    /// The song a swipe has already put on show, until the player gets there.
    @State private var sent: String?
    @State private var waiting: Task<Void, Never>?

    private static let slide = Animation.spring(duration: 0.14, bounce: 0.2)
    private var span: CGFloat { width + 24 }
    private var large: Bool { style == .large }

    var body: some View {
        VStack(alignment: .leading, spacing: large ? 0.17 : 0) {
            ReelRow(turn: titles.turn, at: titles.at, items: titles.items(or: player.track), span: span) { track, resting in
                Marquee(running: resting && style != .mini) {
                    HStack(spacing: large ? 4 : 5) {
                        Text(track?.title ?? "Not Playing").font(titleFont)
                        if style != .mini, track?.explicit == true { ExplicitBadge(font: large ? .system(size: 16.3) : .caption2) }
                    }
                }
                .id(track?.title)
            }
            ReelRow(turn: artists.turn, at: artists.at, items: artists.items(or: player.track), span: span) { track, resting in
                Marquee(running: resting && style != .mini) {
                    Text(track.map(line) ?? " ").font(artistFont).opacity(style == .mini ? 1 : large ? 0.54 : 0.6)
                }
                .id(track.map(line))
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = max(1, $0) }
        .mask { edges }
        .contentShape(.rect)
        .overlay {
            if style != .mini, let track = player.track {
                Menu { GoTo(track: track, source: player.source) } label: { Color.clear.contentShape(.rect) }
                    .menuOrder(.fixed)
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(track.title), \(line(track))")
                    .accessibilityIdentifier("song-name")
            }
        }
        .highPriorityGesture(DragGesture(minimumDistance: 12, coordinateSpace: .global).updating($held) { _, state, _ in state = true }.onChanged(follow).onEnded(release))
        .onChange(of: held) {
            guard !held else { return }
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(50))
                if !held, dragging {
                    dragging = false
                    settle()
                }
            }
        }
        .onAppear { if titles.track == nil { cut(to: player.track) } }
        .onDisappear { waiting?.cancel() }
        .onChange(of: player.track) { _, new in changed(to: new) }
    }

    private var titleFont: Font {
        switch style {
        case .large: .system(size: 20, weight: .semibold)
        case .compact: .system(size: 16, weight: .semibold)
        case .mini: .footnote.weight(.semibold)
        }
    }

    private var artistFont: Font {
        switch style {
        case .large: .system(size: 20)
        case .compact: .system(size: 15)
        case .mini: .caption
        }
    }

    /// Names fade away at both ends; the left one lies outside, so a name at rest is whole.
    private var edges: some View {
        let lead: CGFloat = large ? 22 : 8
        return HStack(spacing: 0) {
            LinearGradient(colors: [.clear, .black], startPoint: .leading, endPoint: .trailing).frame(width: lead)
            Rectangle()
            LinearGradient(colors: [.black, .clear], startPoint: .leading, endPoint: .trailing).frame(width: 16)
        }
        .padding(.leading, -lead)
        .padding(.vertical, -4)
    }

    private func line(_ track: Track) -> String {
        guard let album = track.album?.name, !album.isEmpty else { return track.artistLine }
        return track.artistLine.isEmpty ? album : "\(track.artistLine) · \(album)"
    }

    // MARK: Changing songs

    private func changed(to new: Track?) {
        if new?.videoId == titles.track?.videoId {
            // Already there by a swipe, or only its details changed.
            sent = nil
            waiting?.cancel()
            titles.refresh(new)
            artists.refresh(new)
            return
        }
        sent = nil
        waiting?.cancel()
        // Skipping with a button, the big name is simply another one; only the mini player's slides.
        if style == .mini, !still, titles.track != nil, let new { slide(to: new, by: player.forward ? 1 : -1) } else { cut(to: new) }
    }

    private func cut(to track: Track?) {
        var plain = Transaction()
        plain.disablesAnimations = true
        withTransaction(plain) {
            titles.cut(to: track)
            artists.cut(to: track)
        }
    }

    private func slide(to track: Track, by step: Int) {
        let sameArtist = artists.track.map(line) == line(track)
        titles.put(track, at: step)
        if sameArtist { artists.refresh(track) } else { artists.put(track, at: step) }
        withAnimation(still ? nil : Self.slide) {
            titles.go(step)
            if sameArtist { artists.settle() } else { artists.go(step) }
        }
    }

    // MARK: The finger

    /// The song a swipe leads to. Back only starts the song over once it has played for ten seconds.
    private func neighbour(forward: Bool) -> Track? {
        if forward { return player.upcoming.first?.track }
        return player.position() > 10 ? nil : player.history.last?.track
    }

    private func follow(_ drag: DragGesture.Value) {
        let x = drag.translation.width
        guard sent == nil, player.track != nil, dragging || abs(x) > abs(drag.translation.height) else { return }
        dragging = true
        let step = x < 0 ? 1 : -1
        guard let next = neighbour(forward: x < 0) else {
            // Nothing there: it gives a little.
            titles.pull(x / 3 / span)
            artists.pull(x / 3 / span)
            return
        }
        titles.put(next, at: step)
        titles.pull(x / span)
        if artists.track.map(line) == line(next) {
            artists.pull(0)
        } else {
            artists.put(next, at: step)
            artists.pull(x / span)
        }
    }

    private func release(_ drag: DragGesture.Value) {
        guard dragging else { return }
        dragging = false
        let x = drag.translation.width, far = drag.predictedEndTranslation.width
        let forward = x < 0
        guard abs(far) > min(120, width / 2), (far < 0) == forward else { return settle() }
        if let next = neighbour(forward: forward) {
            sent = next.videoId
            slide(to: next, by: forward ? 1 : -1)
            waiting?.cancel()
            waiting = Task { @MainActor in
                // Should the player end up elsewhere, so does the name.
                try? await Task.sleep(for: .seconds(2))
                guard !Task.isCancelled, sent != nil else { return }
                sent = nil
                if player.track?.videoId != titles.track?.videoId { cut(to: player.track) }
            }
        } else {
            settle()
        }
        if forward { player.next() } else { player.back() }
    }

    private func settle() {
        withAnimation(still ? nil : Self.slide) {
            titles.settle()
            artists.settle()
        }
    }
}

/// Songs side by side on a strip that only ever moves on, so a skip during a
/// skip simply carries on from where the strip is.
private struct Reel {
    struct Item: Identifiable {
        var id: Int
        var track: Track?
    }

    private var songs: [Int: Track] = [:]
    private(set) var at = 0
    /// Which place is in view; between two while moving.
    private(set) var turn = 0.0

    var track: Track? { songs[at] }

    func items(or first: Track?) -> [Item] {
        songs.isEmpty ? [Item(id: at, track: first)] : songs.keys.sorted().map { Item(id: $0, track: songs[$0]) }
    }

    mutating func cut(to track: Track?) {
        songs = track.map { [at: $0] } ?? [:]
        turn = Double(at)
    }

    mutating func refresh(_ track: Track?) { if let track { songs[at] = track } }

    mutating func put(_ track: Track, at step: Int) {
        songs = songs.filter { abs($0.key - at) <= 1 }
        songs[at + step] = track
    }

    mutating func go(_ step: Int) {
        at += step
        turn = Double(at)
    }

    mutating func pull(_ part: CGFloat) { turn = Double(at) - Double(part) }
    mutating func settle() { turn = Double(at) }
}

/// Works out every place anew for each frame, so a song that has just been added slides too.
private struct ReelRow<Line: View>: View, Animatable {
    var turn: Double
    var at: Int
    var items: [Reel.Item]
    var span: CGFloat
    @ViewBuilder var line: (Track?, Bool) -> Line

    var animatableData: Double {
        get { turn }
        set { turn = newValue }
    }

    var body: some View {
        ZStack(alignment: .leading) {
            ForEach(items) { item in
                line(item.track, item.id == at)
                    .offset(x: CGFloat(Double(item.id) - turn) * span)
                    .transition(.identity)
                    .accessibilityHidden(item.id != at)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A line that doesn't fit waits, runs past once, slows down and stops where it began.
struct Marquee<Content: View>: View {
    var running = true
    @ViewBuilder var content: Content
    @State private var space: CGFloat = 0
    @State private var width: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) private var still
    private let gap: CGFloat = 44
    private let speed: CGFloat = 51

    var body: some View {
        let long = running && !still && space > 0 && width > space + 1
        let way = width + gap, slow = min(97, way * 0.45)
        content
            .lineLimit(1)
            .hidden()
            .frame(maxWidth: .infinity, alignment: .leading)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { space = $0 }
            .overlay(alignment: .leading) {
                HStack(spacing: gap) {
                    content.fixedSize().onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
                    if long { content.fixedSize().accessibilityHidden(true) }
                }
                .keyframeAnimator(initialValue: CGFloat(0), repeating: long) { line, x in
                    line.offset(x: x)
                } keyframes: { _ in
                    KeyframeTrack {
                        LinearKeyframe(CGFloat(0), duration: 4.3)
                        LinearKeyframe(slow - way, duration: max(0.1, Double((way - slow) / speed)))
                        // Begins at full speed and ends at none.
                        LinearKeyframe(-way, duration: max(0.1, Double(2 * slow / speed)),
                                       timingCurve: .bezier(startControlPoint: UnitPoint(x: 1.0 / 3, y: 2.0 / 3), endControlPoint: UnitPoint(x: 2.0 / 3, y: 1)))
                    }
                }
                .id(long ? width : 0)
            }
            .clipped()
    }
}

// MARK: - Skipping

/// The two arrows run on: the one ahead shrinks away while a new one grows in behind.
/// Every number is measured from a 60 fps recording of the system player.
struct SkipButton: View {
    var name: String
    /// The height of the arrows.
    var size: CGFloat = 22.5
    var side: CGFloat = 68
    var disc = 0.08
    var back = false
    var action: @MainActor () -> Void
    @State private var taps = 0
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        let count = taps
        Button {
            if !still { taps += 1 }
            action()
        } label: {
            Color.clear
                .frame(width: size * 1.748, height: size)
                .keyframeAnimator(initialValue: 1.0, trigger: taps) { base, time in
                    // Any other animation going on would hold the arrows back from their own.
                    base.overlay { Self.arrows(time, size, count).transaction { $0.animation = nil } }
                } keyframes: { _ in
                    KeyframeTrack {
                        MoveKeyframe(0.0)
                        LinearKeyframe(1.0, duration: 1)
                    }
                }
                .scaleEffect(x: back ? -1 : 1)
        }
        .buttonStyle(SkipStyle(side: side, disc: disc))
        .accessibilityLabel(name)
    }

    /// The arrows `time` seconds after tap number `count`.
    private nonisolated static func arrows(_ time: Double, _ size: CGFloat, _ count: Int) -> some View {
        let step = size * 0.874
        func risen(_ duration: Double, _ bounce: Double = 0) -> Double {
            Spring(duration: duration, bounce: bounce).value(target: 1.0, initialVelocity: 0, time: time)
        }
        let moved = risen(0.512, 0.385)
        // The system brings the new arrow in from further back after the first tap, and slower on every second one.
        let behind = count > 1 ? 0.793 : 0.588
        let shown = risen(count.isMultiple(of: 2) ? 0.56 : 0.21)
        return ZStack {
            Arrow().frame(width: step, height: size).scaleEffect(moved).offset(x: (behind * (moved - 1) - 0.5) * step).opacity(shown)
            Arrow().frame(width: step, height: size).offset(x: (moved - 0.5) * step)
            Arrow().frame(width: step, height: size).scaleEffect(1 - risen(0.211)).offset(x: (0.5 + 0.86 * moved) * step).opacity(1 - risen(0.199))
        }
    }
}

/// The arrows sink under the finger and swing back; a disc lights up behind them on release.
private struct SkipStyle: ButtonStyle {
    var side: CGFloat
    var disc: Double

    func makeBody(configuration: Configuration) -> some View {
        let down = configuration.isPressed
        let sink = Animation.interpolatingSpring(duration: 0.6, bounce: 0.26)
        let press = Animation.interpolatingSpring(duration: 0.3, bounce: 0.16)
        configuration.label
            .animation(down ? sink : sink.delay(0.068)) { $0.scaleEffect(down ? 0.667 : 1) }
            .frame(width: side, height: side)
            .background {
                Circle().fill(.white)
                    .keyframeAnimator(initialValue: 0.0, trigger: down) { $0.opacity($1) } keyframes: { _ in
                        KeyframeTrack {
                            MoveKeyframe(down ? 0 : disc)
                            LinearKeyframe(down ? disc : 0, duration: down ? 0.3 : 0.46, timingCurve: down ? .linear : .easeInOut)
                        }
                    }
                    .frame(width: 62, height: 62)
                    .animation(down ? press : press.delay(0.056)) { $0.scaleEffect(down ? 0.9 : 1) }
            }
            .contentShape(.circle)
            .onChange(of: down) { Touch.busy = $1 }
    }
}

/// A triangle with the system player's round corners.
private struct Arrow: Shape {
    func path(in box: CGRect) -> Path {
        let round = box.height * 0.098
        let core = box.insetBy(dx: round, dy: round)
        let slant = Angle(radians: atan2(core.width, core.height / 2))
        var path = Path()
        path.addArc(center: CGPoint(x: core.minX, y: core.minY), radius: round, startAngle: .degrees(180), endAngle: .degrees(360) - slant, clockwise: false)
        path.addArc(center: CGPoint(x: core.maxX, y: core.midY), radius: round, startAngle: .zero - slant, endAngle: slant, clockwise: false)
        path.addArc(center: CGPoint(x: core.minX, y: core.maxY), radius: round, startAngle: slant, endAngle: .degrees(180), clockwise: false)
        path.closeSubpath()
        return path
    }
}
