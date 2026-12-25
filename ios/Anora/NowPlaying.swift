import AVKit
import MediaPlayer
import SwiftUI
import UIKit

// Sizes and timings here are measured from recordings of Apple Music on iOS 26.

/// Whether a finger is on a control, and when one last was.
@MainActor private enum Touch {
    static var busy = false { didSet { last = .now } }
    static var last = Date.now
}

/// Now Playing as a card: it grows out of the mini player, follows the finger
/// down at full size, and folds back into the mini player when let go.
struct PlayerCard: View {
    @Environment(Router.self) private var router
    @State private var folded = true
    @State private var pull: CGFloat = 0

    var body: some View {
        GeometryReader { safe in
            let insets = safe.safeAreaInsets
            let full = CGSize(width: safe.size.width + insets.leading + insets.trailing, height: safe.size.height + insets.top + insets.bottom)
            let mini = router.miniFrame(in: full)
            ZStack(alignment: .topLeading) {
                Color.black.opacity(folded ? 0 : 0.35 * max(0, 1 - pull / full.height))
                ZStack(alignment: .topLeading) {
                    MiniRow(inline: mini.width < full.width * 0.75, cover: false)
                        .frame(width: mini.width, height: mini.height)
                        .opacity(folded ? 1 : 0)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                    NowPlayingView(folded: folded, mini: mini.height, insets: insets).frame(width: full.width, height: full.height)
                }
                .frame(width: folded ? mini.width : full.width, height: folded ? mini.height : full.height, alignment: .topLeading)
                .background { Rectangle().fill(.ultraThinMaterial).opacity(folded ? 1 : 0) }
                .clipShape(.rect(cornerRadius: folded ? mini.height / 2 : min(40, pull * 2), style: .continuous))
                .contentShape(.rect)
                .gesture(PullDown { pan in follow(pan, height: full.height) })
                .offset(x: folded ? mini.minX : 0, y: folded ? mini.minY : pull)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .ignoresSafeArea()
        }
        .task {
            Touch.busy = false
            withAnimation(.spring(duration: 0.42, bounce: 0)) { folded = false }
        }
        .onChange(of: router.nowPlaying) { _, open in
            guard !open else { return }
            // Ends exactly on the mini player, a hair past it on the way.
            withAnimation(.timingCurve(0.2, 1.05, 0.35, 1, duration: 0.42), completionCriteria: .logicallyComplete) { folded = true } completion: { router.playerFolded() }
        }
        .accessibilityAction(.escape) { router.hidePlayer() }
        .modifier(ProblemAlert(active: true))
    }

    private func follow(_ pan: UIPanGestureRecognizer, height: CGFloat) {
        guard router.nowPlaying else { return }
        let window = pan.view?.window
        switch pan.state {
        case .began: pan.setTranslation(.zero, in: window)
        case .changed: pull = max(0, pan.translation(in: window).y)
        case .ended where pull + pan.velocity(in: window).y * 0.15 > height * 0.3: router.hidePlayer()
        default: withAnimation(.spring(duration: 0.4, bounce: 0.1)) { pull = 0 }
        }
    }
}

/// A finger moving down anywhere but on a control or a list.
private struct PullDown: UIGestureRecognizerRepresentable {
    var moved: (UIPanGestureRecognizer) -> Void

    final class Judge: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            var view = touch.view
            while let here = view {
                if here is UIScrollView { return false }
                view = here.superview
            }
            return true
        }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard !Touch.busy, let pan = recognizer as? UIPanGestureRecognizer else { return false }
            let speed = pan.velocity(in: pan.view)
            return speed.y > abs(speed.x)
        }
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Judge { Judge() }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.maximumNumberOfTouches = 1
        pan.delegate = context.coordinator
        return pan
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) { moved(recognizer) }
}

struct NowPlayingView: View {
    private enum Panel { case none, lyrics, queue }

    /// Down to the mini player: only the cover is left, in the mini player's place for it.
    var folded: Bool
    /// The mini player's height.
    var mini: CGFloat
    var insets: EdgeInsets
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @Environment(Router.self) private var router
    @State private var panel = Panel.none
    /// Under the lyrics the controls leave after a while.
    @State private var controls = true
    @State private var showDiagnostics = false
    @State private var editing: TrackEditRequest?
    private let margin: CGFloat = 32

    var body: some View {
        content.sheet(item: $editing) { request in EditTrackView(track: request.track) }
    }

    private var content: some View {
        VStack(spacing: 0) {
            Button(action: router.hidePlayer) {
                Capsule().fill(.white.opacity(0.3)).frame(width: 60, height: 5).frame(maxWidth: .infinity, minHeight: 28).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .opacity(folded ? 0 : 1)
            .accessibilityLabel("Close")
            .accessibilityIdentifier("close-player")
            .overlay(alignment: .trailing) {
                Button { showDiagnostics = true } label: {
                    Image(systemName: "doc.text")
                        .font(.system(size: 16))
                        .frame(width: 44, height: 28)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Diagnostic logs")
                .opacity(folded ? 0 : 1)
                .allowsHitTesting(!folded)
            }
            GeometryReader { stage($0.size) }
            if controls || panel != .lyrics {
                VStack(spacing: 0) {
                    Scrubber()
                    transport.padding(.top, 24)
                    VolumeRow().padding(.top, 30)
                    bottom.padding(.top, 8)
                }
                .padding(.horizontal, margin)
                .padding(.top, 16)
                .opacity(folded ? 0 : 1)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .padding(insets)
        .buttonStyle(Pressable())
        .foregroundStyle(.white)
        .background { Backdrop(url: player.track?.thumbnail).opacity(folded ? 0 : 1) }
        .environment(\.colorScheme, .dark)
        .sheet(isPresented: $showDiagnostics) {
            NavigationStack {
                ScrollView {
                    Text(SkipDiagnostics.shared.snapshot())
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
                .navigationTitle("Diagnostic logs")
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Close") { showDiagnostics = false }
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Copy") {
                            UIPasteboard.general.string = SkipDiagnostics.shared.snapshot()
                        }
                    }
                }
            }
        }
    }

    // MARK: Cover, title and panels

    /// Everything above the controls. The cover is one view that flies between its two places.
    private func stage(_ size: CGSize) -> some View {
        let compact = panel != .none
        let big = max(100, min(size.width - 48, size.height - 72))
        let side = folded ? 32 : compact ? 72 : big * (player.playing ? 1 : 0.73)
        let shape = RoundedRectangle(cornerRadius: compact || folded ? 6 : 10, style: .continuous)
        return ZStack {
            Group {
                switch panel {
                case .none: EmptyView()
                case .lyrics: LyricsView(lyrics: player.lyrics, loading: player.lyricsLoading, controls: $controls).id(player.track?.videoId).transition(.opacity)
                case .queue: QueueView()
                }
            }
            .animation(.easeOut(duration: 0.3), value: player.track?.videoId)
            .padding(.top, 86)
            .opacity(folded ? 0 : 1)
            .transition(.opacity)

            if compact {
                title(large: false)
                    .frame(height: 72)
                    .padding(.leading, margin + 84)
                    .padding(.trailing, margin)
                    .padding(.top, 6)
                    .frame(maxHeight: .infinity, alignment: .top)
                    .opacity(folded ? 0 : 1)
                    .transition(.opacity)
            } else {
                title(large: true)
                    .padding(.horizontal, margin)
                    .frame(maxHeight: .infinity, alignment: .bottom)
                    .opacity(folded ? 0 : 1)
                    .transition(.offset(y: -160).combined(with: .opacity))
            }

            Button { if compact { show(.none) } } label: {
                Cover(url: player.track?.thumbnail)
                    .frame(width: side, height: side)
                    .clipShape(shape)
                    // Cast by a plain shape, which is far cheaper than by a picture.
                    .background { shape.fill(.black).shadow(color: .black.opacity(folded ? 0 : compact ? 0.15 : 0.35), radius: compact ? 6 : 24, y: compact ? 2 : 12) }
            }
            .buttonStyle(.plain)
            .allowsHitTesting(compact)
            .accessibilityHidden(!compact)
            .accessibilityLabel("Show artwork")
            // Folded, it lies in the middle of the mini player's place for it; the stage starts under the close bar.
            .position(x: folded ? 32 : compact ? margin + 36 : size.width / 2, y: folded ? mini / 2 - insets.top - 28 : compact ? 42 : (size.height - 60) / 2)
            // The cover steps back while the music is paused.
            .animation(.spring(duration: 0.5, bounce: 0.3), value: player.playing)
        }
    }

    private func show(_ new: Panel) {
        withAnimation(.spring(duration: 0.45, bounce: 0.12)) {
            controls = true
            panel = panel == new ? .none : new
        }
    }

    private func title(large: Bool) -> some View {
        HStack(spacing: 16) {
            PlayingDetails(large: large)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let track = player.track {
                let saved = library.has(track)
                Button(saved ? "Remove from Library" : "Add to Library", systemImage: saved ? "star.fill" : "star") {
                    withAnimation { library.toggle(track) }
                }
                .contentTransition(.symbolEffect(.replace))
                .modifier(RoundButton())
                Menu { TrackMenu(track: track, edit: { editing = TrackEditRequest(track: track) }) } label: { Label("More", systemImage: "ellipsis").modifier(RoundButton()) }.buttonStyle(.plain)
            }
        }
    }

    // MARK: Buttons

    private var transport: some View {
        HStack(spacing: 35) {
            SkipButton(name: "Back", size: 23, back: true, action: player.back)
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill", action: player.toggle)
                .font(.system(size: 44))
                .contentTransition(.symbolEffect(.replace.downUp))
                .accessibilityIdentifier("play-pause")
            SkipButton(name: "Next", size: 23, action: player.next).accessibilityIdentifier("next-song")
        }
        .labelStyle(.iconOnly)
        .buttonStyle(TransportStyle())
    }

    private var bottom: some View {
        HStack(alignment: .top, spacing: 0) {
            toggle("Lyrics", panel == .lyrics ? "quote.bubble.fill" : "quote.bubble", .lyrics).frame(maxWidth: .infinity)
            VStack(spacing: 0) {
                Image(systemName: player.output?.icon ?? "airplay.audio")
                    .font(.system(size: 20))
                    .frame(width: 44, height: 40)
                    // The system's own button does the work, unseen.
                    .overlay { RoutePicker() }
                Text(player.output?.name ?? " ").font(.caption2.weight(.medium)).lineLimit(1)
            }
            .opacity(0.65)
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .combine)
            .accessibilityLabel("AirPlay")
            toggle("Queue", "list.bullet", .queue)
                .overlay(alignment: .topTrailing) {
                    if panel != .queue, let mode = player.state.shuffle ? "shuffle" : player.state.repeat == "one" ? "repeat.1" : player.state.repeat == "all" ? "repeat" : nil {
                        Image(systemName: mode).font(.system(size: 9, weight: .bold)).padding(4).background(.white.opacity(0.2), in: .circle)
                    }
                }
                .frame(maxWidth: .infinity)
        }
        .padding(.horizontal, -4)
    }

    /// Lit up, the icon is cut out of a pale disc.
    private func toggle(_ name: String, _ icon: String, _ which: Panel) -> some View {
        let on = panel == which
        return Button { show(which) } label: {
            ZStack {
                Circle().frame(width: 34, height: 34).opacity(on ? 1 : 0)
                Image(systemName: icon).font(.system(size: 19)).scaleEffect(on ? 0.85 : 1).blendMode(on ? .destinationOut : .normal)
            }
            .compositingGroup()
            .opacity(0.65)
            .frame(width: 44, height: 40)
            .contentShape(.rect)
        }
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct RoundButton: ViewModifier {
    func body(content: Content) -> some View {
        content.labelStyle(.iconOnly).font(.system(size: 16, weight: .semibold)).frame(width: 32, height: 32).background(.white.opacity(0.12), in: .circle)
    }
}

/// Dims while pressed, and keeps the card from being pulled down by it.
private struct Pressable: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.5 : 1).onChange(of: configuration.isPressed) { Touch.busy = $1 }
    }
}

/// The cover, which stays until the next one is there.
private struct Cover: View {
    var url: String?
    @State private var shown: UIImage?

    init(url: String?) {
        self.url = url
        _shown = State(initialValue: Self.atHand(url))
    }

    /// The best that is loaded already: the full size, else what a list or the mini player used.
    private static func atHand(_ url: String?) -> UIImage? {
        url.flatMap { url in [1200, 226, 120].lazy.compactMap { ImageLoader.cached(url, pixels: $0) }.first }
    }

    var body: some View {
        Rectangle()
            .fill(Color(white: 0.25))
            .overlay {
                if let shown { Image(uiImage: shown).resizable().scaledToFill() } else { Image(systemName: "music.note").foregroundStyle(.tertiary) }
            }
            .clipped()
            .task(id: url) {
                let ready = Self.atHand(url)
                if ready != nil { shown = ready }
                var full: UIImage?
                if let url { full = await ImageLoader.load(url, pixels: 1200) }
                if !Task.isCancelled { shown = full ?? ready }
            }
    }
}

/// A disc appears under the finger and the icon shrinks into it.
private struct TransportStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.75 : 1)
            .frame(width: 72, height: 72)
            .background(.white.opacity(configuration.isPressed ? 0.14 : 0), in: .circle)
            .contentShape(.circle)
            .animation(.spring(duration: 0.3, bounce: 0.35), value: configuration.isPressed)
            .onChange(of: configuration.isPressed) { Touch.busy = $1 }
    }
}

/// Temporary in-app capture for testing repeated skip animations on a sideloaded device.
private final class SkipDiagnostics: @unchecked Sendable {
    static let shared = SkipDiagnostics()
    private let lock = NSLock()
    private var lines: [String] = []

    func record(_ message: String) {
        lock.lock()
        defer { lock.unlock() }
        lines.append(message)
        if lines.count > 3000 { lines.removeFirst(lines.count - 3000) }
        print(message)
    }

    func snapshot() -> String {
        lock.lock()
        defer { lock.unlock() }
        return lines.isEmpty ? "No diagnostics recorded yet." : lines.joined(separator: "\n")
    }
}

/// Skip controls keep their hit area steady while the arrows animate.
private struct SkipTransportStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .frame(width: 72, height: 72)
            .background(.white.opacity(configuration.isPressed ? 0.10 : 0), in: .circle)
            .contentShape(.circle)
            .onChange(of: configuration.isPressed) { Touch.busy = $1 }
    }
}

struct SkipButton: View {
    var name: String
    var size: CGFloat
    var back = false
    var action: @MainActor () -> Void
    @State private var taps = 0
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        Button {
            taps += 1
            action()
        } label: {
            SkipArrows(size: size, trigger: taps, still: still)
                .frame(width: size * 1.72, height: size)
                .scaleEffect(x: back ? -1 : 1)
                .accessibilityHidden(true)
        }
        .buttonStyle(SkipTransportStyle())
        .accessibilityLabel(name)
    }
}

/// The model layers always contain the resting icon. Each tap adds a fresh
/// animation with explicit start and end values, including during rapid taps.
private struct SkipArrows: UIViewRepresentable {
    var size: CGFloat
    var trigger: Int
    var still: Bool

    final class ArrowsView: UIView {
        private var arrows: [CAShapeLayer] = []
        private var side: CGFloat = 0
        var lastTrigger = 0

        func configure(size: CGFloat) {
            guard side != size else { return }
            side = size
            arrows.forEach { $0.removeFromSuperlayer() }
            arrows = (0..<3).map { _ in CAShapeLayer() }
            let w = size * 0.86
            let h = size
            // Trim each vertex by the same distance and join the edges with
            // tangent curves, like the rounded triangles in the system player.
            let vertices = [CGPoint(x: 0, y: 0), CGPoint(x: w, y: h/2), CGPoint(x: 0, y: h)]
            let trim = min(w, h) * 0.19
            func towards(_ point: CGPoint, _ other: CGPoint) -> CGPoint {
                let dx = other.x - point.x
                let dy = other.y - point.y
                let length = hypot(dx, dy)
                return CGPoint(x: point.x + dx * trim / length, y: point.y + dy * trim / length)
            }
            let path = UIBezierPath()
            for index in vertices.indices {
                let vertex = vertices[index]
                let entry = towards(vertex, vertices[(index + 2) % 3])
                let exit = towards(vertex, vertices[(index + 1) % 3])
                if index == 0 { path.move(to: entry) } else { path.addLine(to: entry) }
                path.addQuadCurve(to: exit, controlPoint: vertex)
            }
            path.close()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            for (index, arrow) in arrows.enumerated() {
                arrow.bounds = CGRect(x: 0, y: 0, width: w, height: h)
                arrow.path = path.cgPath
                arrow.fillColor = UIColor.white.cgColor
                arrow.position = CGPoint(x: (index == 2 ? 1.5 : 0.5) * w, y: h/2)
                arrow.opacity = index == 0 ? 0 : 1
                arrow.transform = CATransform3DMakeScale(index == 0 ? 0 : 1, index == 0 ? 0 : 1, 1)
                layer.addSublayer(arrow)
            }
            CATransaction.commit()
        }

        func boost() {
            let w = side * 0.86
            for (index, arrow) in arrows.enumerated() {
                arrow.removeAnimation(forKey: "boost")
                let slide = CABasicAnimation(keyPath: "position.x")
                switch index {
                case 0: // Grow from the leading edge.
                    slide.fromValue = 0
                    slide.toValue = 0.5 * w
                case 1: // The existing leading arrow moves to the trailing slot.
                    slide.fromValue = 0.5 * w
                    slide.toValue = 1.5 * w
                default: // Shrink toward the trailing edge.
                    slide.fromValue = 1.5 * w
                    slide.toValue = 2 * w
                }
                let scale = CABasicAnimation(keyPath: "transform.scale")
                scale.fromValue = index == 0 ? 0 : 1
                scale.toValue = index == 2 ? 0 : 1
                var animations: [CAAnimation] = [slide, scale]
                if index != 1 {
                    let fade = CABasicAnimation(keyPath: "opacity")
                    fade.fromValue = index == 0 ? 0 : 1
                    fade.toValue = index == 0 ? 1 : 0
                    animations.append(fade)
                }
                let group = CAAnimationGroup()
                for animation in animations { animation.duration = 0.42 }
                group.animations = animations
                group.duration = 0.42
                group.timingFunction = CAMediaTimingFunction(controlPoints: 0.18, 0.75, 0.25, 1)
                arrow.add(group, forKey: "boost")
            }

            // The system icon briefly grows as the arrows settle into place.
            // Animate the whole icon about its center after the main movement.
            layer.removeAnimation(forKey: "settle")
            let settle = CAKeyframeAnimation(keyPath: "transform.scale")
            settle.values = [1, 1.06, 1]
            settle.keyTimes = [0, 0.45, 1]
            settle.timingFunctions = [
                CAMediaTimingFunction(name: .easeOut),
                CAMediaTimingFunction(name: .easeInEaseOut)
            ]
            settle.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + 0.27
            settle.duration = 0.28
            settle.fillMode = .backwards
            layer.add(settle, forKey: "settle")
        }
    }

    func makeUIView(context: Context) -> ArrowsView {
        let view = ArrowsView()
        view.isUserInteractionEnabled = false
        view.clipsToBounds = true
        view.lastTrigger = trigger
        view.configure(size: size)
        return view
    }

    func updateUIView(_ view: ArrowsView, context: Context) {
        view.configure(size: size)
        guard view.lastTrigger != trigger else { return }
        view.lastTrigger = trigger
        if !still { view.boost() }
    }
}

/// A line that doesn't fit glides past, over and over.
struct Marquee<Content: View>: View {
    @ViewBuilder var content: Content
    @State private var space: CGFloat = 0
    @State private var width: CGFloat = 0
    @State private var settled = false
    @Environment(\.accessibilityReduceMotion) private var still
    private let gap: CGFloat = 44

    var body: some View {
        let wide = width > space + 1 && space > 0
        let long = wide && settled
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
                .keyframeAnimator(initialValue: CGFloat(0), repeating: long && !still) { line, x in
                    line.offset(x: x)
                } keyframes: { _ in
                    KeyframeTrack {
                        LinearKeyframe(CGFloat(0), duration: 2)
                        LinearKeyframe(-(width + gap), duration: max(1, (width + gap) / 32))
                    }
                }
                .id(long ? width : 0)
            }
            .mask {
                LinearGradient(stops: [.init(color: .black, location: wide ? 0.88 : 1), .init(color: wide ? .clear : .black, location: 1)], startPoint: .leading, endPoint: .trailing)
            }
            // Not before the name has slid into place.
            .task {
                try? await Task.sleep(for: .seconds(1))
                settled = true
            }
    }
}

/// A song's name. Swiping it skips, and the next name slides in behind it.
struct SongSwipe<Content: View>: View {
    /// Whether a tap offers the song's playlist, album and artist.
    var leads = false
    /// Determines which changes need a slide.
    var identity: (Track?) -> String = { $0?.videoId ?? "" }
    @ViewBuilder var content: (Track?) -> Content
    @Environment(Player.self) private var player
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var displayed: Track?
    @State private var outgoing: Track?
    @State private var direction: CGFloat = 1
    @State private var progress: CGFloat = 1
    @State private var startOffset: CGFloat = 0
    @State private var drag: CGFloat = 0
    @State private var width: CGFloat = 0
    @State private var motion: Task<Void, Never>?
    @State private var release: Task<Void, Never>?

    var body: some View {
        // The hidden copy fixes the row's size. Sliding copies never affect layout.
        content(displayed ?? player.track)
            .hidden()
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .leading) {
                ZStack(alignment: .leading) {
                    if let outgoing {
                        content(outgoing)
                            .offset(x: startOffset * (1 - progress) - direction * width * progress)
                            .opacity(1 - progress)
                            .accessibilityHidden(true)
                    }
                    content(displayed ?? player.track)
                        .offset(x: (direction * width + startOffset) * (1 - progress))
                        .opacity(progress)
                        .accessibilityHidden(leads)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .offset(x: drag)
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .onAppear { displayed = player.track }
            .onDisappear { motion?.cancel(); release?.cancel() }
            .onChange(of: player.track) { _, new in
                guard identity(displayed) != identity(new) else {
                    displayed = new
                    return
                }
                motion?.cancel()
                release?.cancel()
                var reset = Transaction(animation: nil)
                reset.disablesAnimations = true
                withTransaction(reset) {
                    outgoing = displayed
                    displayed = new
                    direction = player.forward ? 1 : -1
                    startOffset = drag
                    drag = 0
                    progress = 0
                }
                motion = Task { @MainActor in
                    // Commit the initial positions before starting the animation.
                    try? await Task.sleep(for: .milliseconds(50))
                    guard !Task.isCancelled else { return }
                    withAnimation(still ? .linear(duration: 0.01) : .timingCurve(0.22, 0.8, 0.25, 1, duration: 0.42)) {
                        progress = 1
                    }
                }
            }
            .clipped()
            .contentShape(.rect)
            .overlay {
                if leads, let track = player.track {
                    Menu { GoTo(track: track, source: player.source) } label: { Color.clear.contentShape(.rect) }
                        .menuOrder(.fixed)
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(track.title), \(track.artistLine)")
                        .accessibilityIdentifier("song-name")
                }
            }
            .highPriorityGesture(DragGesture(minimumDistance: 15).onChanged { value in
                guard abs(value.translation.width) > abs(value.translation.height) else { return }
                drag = max(-width, min(width, value.translation.width))
            }.onEnded { value in
                let predicted = value.predictedEndTranslation.width
                if abs(drag) > 0, predicted < -120 || predicted > 120 {
                    if predicted < 0 { player.next() } else { player.back() }
                    release?.cancel()
                    release = Task { @MainActor in
                        try? await Task.sleep(for: .seconds(1))
                        guard !Task.isCancelled else { return }
                        withAnimation(.easeOut(duration: 0.25)) { drag = 0 }
                    }
                } else {
                    withAnimation(.easeOut(duration: 0.25)) { drag = 0 }
                }
            })
    }
}

/// The cover's colours, blurred and slowly turning. The system turns and fades
/// the picture by itself, so the app has nothing to do for it.
private struct Backdrop: View {
    var url: String?
    @State private var image: UIImage?
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        Turning(image: image, still: still)
            .overlay(LinearGradient(colors: [.black.opacity(0.25), .black.opacity(0.6)], startPoint: .top, endPoint: .bottom))
            .background(.black)
            .clipped()
            .accessibilityHidden(true)
            .task(id: url) {
                var new: UIImage?
                if let url { new = await ImageLoader.blurred(url) }
                if !Task.isCancelled { image = new }
            }
    }

    private struct Turning: UIViewRepresentable {
        var image: UIImage?
        var still: Bool

        final class Plate: UIView {
            let picture = UIImageView()

            override func layoutSubviews() {
                super.layoutSubviews()
                let side = hypot(bounds.width, bounds.height)
                picture.bounds.size = CGSize(width: side, height: side)
                picture.center = CGPoint(x: bounds.midX, y: bounds.midY)
            }
        }

        func makeUIView(context: Context) -> Plate {
            let plate = Plate()
            plate.isUserInteractionEnabled = false
            plate.picture.contentMode = .scaleAspectFill
            plate.picture.clipsToBounds = true
            plate.picture.image = image
            plate.addSubview(plate.picture)
            if !still {
                let turn = CABasicAnimation(keyPath: "transform.rotation")
                turn.byValue = 2 * Double.pi
                turn.duration = 80
                turn.repeatCount = .infinity
                turn.isRemovedOnCompletion = false
                plate.picture.layer.add(turn, forKey: "turn")
            }
            return plate
        }

        func updateUIView(_ plate: Plate, context: Context) {
            guard plate.picture.image !== image else { return }
            let fade = CATransition()
            fade.type = .fade
            fade.duration = 0.8
            plate.picture.layer.add(fade, forKey: "fade")
            plate.picture.image = image
        }
    }
}

// MARK: - Position and volume

/// The one bar behind both sliders. It swells while held, and moves from
/// where it was: touching it alone doesn't jump.
private struct Bar: View {
    /// 0 to 1.
    var value: Double
    @Binding var held: Double?
    var moved: @MainActor (Double) -> Void = { _ in }
    var released: @MainActor (Double) -> Void = { _ in }
    @State private var start = 0.0
    @State private var width: CGFloat = 1
    /// Also turns false when the system takes the touch away.
    @GestureState private var touching = false

    var body: some View {
        let full = min(1, max(0, held ?? value))
        Capsule()
            .fill(.white.opacity(0.22))
            .overlay(alignment: .leading) { Rectangle().fill(.white.opacity(held == nil ? 0.62 : 1)).frame(width: width * full) }
            .clipShape(.capsule)
            .frame(height: held == nil ? 7 : 14)
            .scaleEffect(x: held == nil ? 1 : 1.03)
            .animation(.spring(duration: 0.3, bounce: 0.2), value: held == nil)
            .frame(height: 30)
            .contentShape(.rect)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = max(1, $0) }
            .gesture(DragGesture(minimumDistance: 0).updating($touching) { _, state, _ in state = true }.onChanged { drag in
                if held == nil { start = value }
                Touch.busy = true
                let new = min(1, max(0, start + drag.translation.width / width))
                held = new
                if drag.translation.width != 0 { moved(new) }
            })
            .onChange(of: touching) {
                guard !touching else { return }
                Touch.busy = false
                guard let last = held else { return }
                if abs(last - start) > 0.0001 { released(last) }
                held = nil
            }
    }
}

private struct Scrubber: View {
    @Environment(Player.self) private var player
    @State private var held: Double?

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.2)) { context in
            let duration = max(player.duration, 1)
            let position = held.map { $0 * duration } ?? player.position(at: context.date)
            VStack(spacing: 0) {
                Bar(value: position / duration, held: $held, released: { player.seek(to: $0 * duration) })
                HStack {
                    Text(time(position))
                    Spacer()
                    Text("\u{2212}" + time(max(0, player.duration - position)))
                }
                .font(.system(size: 11.5, weight: .medium))
                .monospacedDigit()
                .opacity(held == nil ? 0.45 : 0.9)
            }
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

/// The phone's volume. Apps may only change it through the system's own
/// slider, so that one sits unseen behind ours and is moved along.
@MainActor @Observable
private final class Volume {
    static let shared = Volume()
    private(set) var level = Double(AVAudioSession.sharedInstance().outputVolume)
    @ObservationIgnored let system = MPVolumeView(frame: CGRect(x: 0, y: 0, width: 200, height: 30))
    @ObservationIgnored private var watch: NSKeyValueObservation?

    private init() {
        watch = AVAudioSession.sharedInstance().observe(\.outputVolume, options: .new) { _, change in
            guard let new = change.newValue else { return }
            Task { @MainActor in Volume.shared.level = Double(new) }
        }
    }

    func set(_ new: Double) {
        level = new
        guard let slider = system.subviews.lazy.compactMap({ $0 as? UISlider }).first else { return }
        slider.setValue(Float(new), animated: false)
        slider.sendActions(for: .valueChanged)
    }
}

private struct VolumeRow: View {
    @State private var held: Double?
    private let volume = Volume.shared

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "speaker.fill")
            Bar(value: volume.level, held: $held, moved: volume.set)
            Image(systemName: "speaker.wave.3.fill")
        }
        .font(.system(size: 12))
        .foregroundStyle(.white.opacity(held == nil ? 0.62 : 1))
        .background { SystemVolume().frame(width: 200, height: 30).opacity(0.011).allowsHitTesting(false).accessibilityHidden(true) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Volume")
        .accessibilityIdentifier("volume")
        .accessibilityValue(volume.level.formatted(.percent.precision(.fractionLength(0))))
        .accessibilityAdjustableAction { volume.set(min(1, max(0, volume.level + ($0 == .increment ? 0.0625 : -0.0625)))) }
    }
}

private struct SystemVolume: UIViewRepresentable {
    func makeUIView(context: Context) -> MPVolumeView { Volume.shared.system }
    func updateUIView(_ view: MPVolumeView, context: Context) {}
}

private struct RoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let view = AVRoutePickerView()
        view.tintColor = .clear
        view.activeTintColor = .clear
        return view
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
}

// MARK: - Lyrics

struct LyricsView: View {
    /// Handed in, so a view on its way out keeps the words it had.
    var lyrics: Lyrics?
    var loading: Bool
    @Binding var controls: Bool
    @Environment(Player.self) private var player
    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var current: Int?
    /// How many lines are built: a whole song at once would hold up the screen.
    @State private var built = 0
    /// While the listener scrolls, the lyrics hold still and lose their blur.
    @State private var browsing = false
    @State private var dragging = false
    @State private var scrollY: CGFloat = 0
    @State private var dragBase: CGFloat = 0
    @State private var places = Places()
    /// How far from the top the sung line rests.
    private let rest: CGFloat = 60

    /// Where things are; nothing has to redraw when it changes.
    private final class Places {
        /// Stable heights of the lyric rows.
        var heights: [Int: CGFloat] = [:]
        var lastMove = Date.distantPast
        var browsingUntil = Date.distantPast
    }

    var body: some View {
        if let lyrics {
            Group {
                if lyrics.synced {
                    GeometryReader { geometry in
                        lyricRows(lyrics)
                            .fixedSize(horizontal: false, vertical: true)
                            .offset(y: -scrollY)
                            .frame(width: geometry.size.width, height: geometry.size.height, alignment: .topLeading)
                            .clipped()
                            .contentShape(.rect)
                            .highPriorityGesture(DragGesture(minimumDistance: 8)
                                .onChanged { value in
                                    if !dragging {
                                        dragging = true
                                        dragBase = scrollY
                                        withAnimation(.easeOut(duration: 0.2)) { browsing = true }
                                    }
                                    places.browsingUntil = .now + 4
                                    let maximum = max(0, places.heights.values.reduce(0, +) + rest + 460 - geometry.size.height)
                                    scrollY = min(maximum, max(0, dragBase - value.translation.height))
                                    if value.translation.height > 0 { reveal() }
                                }
                                .onEnded { value in
                                    let extra = value.predictedEndTranslation.height - value.translation.height
                                    let maximum = max(0, places.heights.values.reduce(0, +) + rest + 460 - geometry.size.height)
                                    withAnimation(.timingCurve(0.15, 0.7, 0.25, 1, duration: 0.55)) {
                                        scrollY = min(maximum, max(0, scrollY - extra))
                                    }
                                    dragging = false
                                    places.browsingUntil = .now + 8
                                })
                            .simultaneousGesture(TapGesture().onEnded { reveal() })
                    }
                } else {
                    ScrollView { lyricRows(lyrics) }
                }
            }
            .mask(LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.1), .init(color: .black, location: 0.82), .init(color: .clear, location: 1)],
                                 startPoint: .top, endPoint: .bottom))
            .opacity(built > 0 ? 1 : 0)
            .animation(.easeOut(duration: 0.35), value: built > 0)
            .task {
                await build(lyrics)
                if lyrics.synced { await follow(lyrics) }
            }
            .accessibilityIdentifier("lyrics")
        } else if loading {
            Waiting()
        } else {
            ContentUnavailableView("No Lyrics", systemImage: "quote.bubble", description: Text("Nobody has written down this song's words yet."))
        }
    }

    private func lyricRows(_ lyrics: Lyrics) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            let first = Self.first(current, lyrics)
            ForEach(Array(lyrics.lines.prefix(built).enumerated()), id: \.offset) { i, line in
                let active = !lyrics.synced || current.map { first...max(first, $0) ~= i } ?? false
                Button {
                    player.seek(to: line.start / 1000)
                    places.browsingUntil = .distantPast
                    reveal()
                } label: {
                    LineView(line: line, until: i + 1 < lyrics.lines.count ? lyrics.lines[i + 1].start : line.start + 4000,
                             active: active, passed: i < first, dim: browsing ? 0.5 : 0.28) { places.heights[i] = $0 }
                }
                .buttonStyle(.plain)
                .disabled(!lyrics.synced)
                .blur(radius: active || browsing ? 0 : min(5, 1.2 + CGFloat(i < first ? first - i : i - (current ?? 0)) * 0.8))

            }
            if built >= lyrics.lines.count {
                Text("Lyrics from \(lyrics.label)").font(.footnote).opacity(0.5)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 32)
        .padding(.top, rest)
        .padding(.bottom, lyrics.synced ? 460 : 60)
    }

    /// Shows only when the words take a while; most are here sooner.
    private struct Waiting: View {
        @State private var late = false

        var body: some View {
            ProgressView().tint(.white).opacity(late ? 1 : 0).frame(maxWidth: .infinity, maxHeight: .infinity).task {
                try? await Task.sleep(for: .seconds(1))
                withAnimation { late = true }
            }
        }
    }

    /// What can be seen first, once the new song's name has slid in, and the rest bit by bit.
    private func build(_ lyrics: Lyrics) async {
        guard !Task.isCancelled else { return }
        if lyrics.synced { current = Self.line(at: player.position() * 1000, in: Self.starts(lyrics)) }
        built = min(lyrics.lines.count, (current ?? 0) + 8)
        built = lyrics.lines.count
    }

    private func reveal() {
        Touch.last = .now
        if !controls { withAnimation(.spring(duration: 0.4)) { controls = true } }
    }

    /// When each line comes up: a little ahead of its first word, so it is in
    /// place by then, but not while the line before is still being sung.
    private static func starts(_ lyrics: Lyrics) -> [Double] {
        lyrics.lines.indices.map { i in
            let start = lyrics.lines[i].start
            guard i > 0 else { return start }
            let before = lyrics.lines[i - 1]
            let free = start - max(before.words.last?.end ?? before.end ?? before.start, before.background?.words.last?.end ?? 0)
            return start - min(300, max(0, free))
        }
    }

    /// The first line lit, which is where the page rests.
    private static func first(_ line: Int?, _ lyrics: Lyrics) -> Int { line.map { lyrics.lines[$0].litFrom } ?? 0 }

    private static func line(at time: Double, in starts: [Double]) -> Int? { starts.lastIndex { $0 <= time } }

    private func follow(_ lyrics: Lyrics) async {
        let starts = Self.starts(lyrics)
        // The song may be well under way already.
        var owed = true, first = true
        while !Task.isCancelled {
            let new = Self.line(at: player.position() * 1000, in: starts)
            if browsing, !dragging, places.browsingUntil < .now {
                withAnimation(.easeOut(duration: 0.3)) { browsing = false }
                owed = true
            }
            if browsing {
                if new != current { withAnimation(Glide.curve) { current = new } }
            } else if owed || new != current {
                owed = !bring(new, of: lyrics, jump: first)
                if !owed { first = false }
            }
            let resting = places.lastMove + Glide.length < .now
            // Not on top of a line change: one thing moves at a time.
            if resting, controls, player.playing, !voiceOver, !Touch.busy, Touch.last + 5 < .now { withAnimation(.spring(duration: 0.4)) { controls = false } }
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    /// False while the lines before it aren't laid out yet.
    private func bring(_ new: Int?, of lyrics: Lyrics, jump: Bool) -> Bool {
        let line = Self.first(new, lyrics)
        // Counted up rather than measured: during a glide the lines are still on their way.
        var target: CGFloat? = line < built ? 0 : nil
        for i in 0..<line { target = places.heights[i].flatMap { height in target.map { $0 + height } } }
        guard let target else {
            if new != current { withAnimation(Glide.curve) { current = new } }
            return false
        }
        if jump {
            var reset = Transaction(animation: nil)
            reset.disablesAnimations = true
            withTransaction(reset) {
                current = new
                scrollY = target
            }
        } else {
            let distance = target - scrollY
            if abs(distance) > 1 { places.lastMove = .now }
            // One curve for the page, the light and the adlibs' room, so nothing pulls against the rest.
            if still || abs(distance) >= 1000 {
                current = new
                scrollY = target
            } else {
                withAnimation(Glide.curve) {
                    current = new
                    scrollY = target
                }
            }
        }
        return true
    }
}

/// Timing shared by the scrolling position and lyric highlighting.
private enum Glide {
    static let curve = Animation.timingCurve(0.20, 0.75, 0.25, 1, duration: 0.68)
    static let length = 0.68

    static func delay(for line: Int, current: Int) -> Double {
        min(0.15, Double(max(0, line - current)) * 0.025)
    }
}

private struct LineView: View {
    var line: LyricLine
    /// When the next line starts.
    var until: Double
    var active: Bool
    var passed: Bool
    var dim: Double
    /// Reports the stable row height used to position the lyrics.
    var measured: (CGFloat) -> Void
    @Environment(Player.self) private var player
    private static let gap: CGFloat = 26

    var body: some View {
        TimelineView(.animation(paused: !active)) { context in
            // The words are one text whatever is being sung, so they can't move or wrap differently.
            let now = active ? player.position(at: context.date) * 1000 : passed ? (line.end ?? until) : line.start - 1
            if line.text.isEmpty {
                dots(now)
            } else {
                let singing = Singing(now: now, start: line.start, end: line.end ?? until, lit: active ? 1 : 0, dim: dim)
                VStack(alignment: line.trailing ? .trailing : .leading, spacing: 0) {
                    Self.text(line.text, line.words).textRenderer(singing)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { measured($0 + Self.gap) }
                    if let adlib = line.background, active {
                        // There only while its line is lit, and without its brackets.
                        Self.text(Self.bare(adlib.text), adlib.words.map { LyricWord(start: $0.start, end: $0.end, text: Self.bare($0.text)) }).textRenderer(singing)
                            .font(.title3.bold())
                            .padding(.top, 4)
                            .fixedSize(horizontal: false, vertical: true)
                            .opacity(0.7)
                            .transition(.opacity)
                    }
                }
                .padding(.bottom, Self.gap)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: {
            if line.text.isEmpty { measured($0) }
        }
        .font(.system(size: 34, weight: .bold))
        .multilineTextAlignment(line.trailing ? .trailing : .leading)
        .frame(maxWidth: .infinity, alignment: line.trailing ? .trailing : .leading)
        // Leaves the other singer's side free.
        .padding(line.trailing ? .leading : .trailing, 24)
        .scaleEffect(active ? 1 : 0.98, anchor: line.trailing ? .trailing : .leading)
        .contentShape(.rect)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(line.text.isEmpty ? "Instrumental" : line.text)
    }

    /// Three dots light up one after another until the singing starts. They take no room before and after.
    private func dots(_ now: Double) -> some View {
        let done = min(1, max(0, (now - line.start) / max(1, until - line.start)))
        let breath = active ? 1 + 0.08 * sin(now / 1000 * .pi / 1.6) : 0.6
        return HStack(spacing: 10) {
            ForEach(0..<3, id: \.self) { i in
                Circle().frame(width: 13, height: 13).opacity(0.25 + 0.75 * min(1, max(0, done * 3 - Double(i))))
            }
        }
        .scaleEffect(breath, anchor: .leading)
        .frame(height: 14 + Self.gap, alignment: .top)
        .opacity(active ? 1 : 0)
    }

    private static func bare(_ text: String) -> String { text.filter { !"()（）".contains($0) } }

    /// The line cut at its words, each piece knowing when it's sung.
    private static func text(_ line: String, _ words: [LyricWord]) -> Text {
        var rest = line[...]
        var out = Text(verbatim: "")
        for (i, word) in words.enumerated() {
            guard let found = rest.range(of: word.text.trimmingCharacters(in: .whitespaces)) else { continue }
            var end = i + 1 < words.count ? found.upperBound : rest.endIndex
            // Spaces and commas go with the word before them.
            if i + 1 < words.count, let next = rest.range(of: words[i + 1].text.trimmingCharacters(in: .whitespaces), range: found.upperBound..<rest.endIndex) { end = next.lowerBound }
            out = out + Text(verbatim: String(rest[..<end])).customAttribute(WordTime(start: word.start, end: word.end))
            rest = rest[end...]
        }
        return rest.isEmpty ? out : out + Text(verbatim: String(rest))
    }
}

private struct WordTime: TextAttribute {
    var start: Double
    var end: Double
}

/// Draws a lyric line with its words filling from left to right as they are sung.
private struct Singing: TextRenderer {
    /// Playback times in milliseconds.
    var now: Double
    var start: Double
    var end: Double
    var lit: Double
    var dim: Double

    var animatableData: AnimatablePair<Double, Double> {
        get { AnimatablePair(lit, dim) }
        set { lit = newValue.first; dim = newValue.second }
    }

    var displayPadding: EdgeInsets { EdgeInsets(top: 14, leading: 0, bottom: 14, trailing: 0) }

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        // Map word timing to distance across the entire layout, including wrapped rows.
        let rows = layout.map { Array($0) }
        let runs = rows.flatMap { $0 }
        let widths = runs.map { max(0, $0.typographicBounds.rect.width) }
        let total = widths.reduce(0, +)
        var distance: CGFloat = 0
        var cursor: CGFloat = 0
        let timed = runs.contains { $0[WordTime.self] != nil }
        for (index, run) in runs.enumerated() {
            let width = widths[index]
            let fraction: Double
            if let word = run[WordTime.self] {
                fraction = min(1, max(0, (now - word.start) / max(1, word.end - word.start)))
            } else if !timed {
                fraction = min(1, max(0, (now - start) / max(1, end - start)))
                distance = total * fraction
                break
            } else {
                fraction = now >= end ? 1 : 0
            }
            if fraction > 0 { distance = cursor + width * fraction }
            cursor += width
        }
        var traversed: CGFloat = 0
        for row in rows {
            for run in row {
                var base = context
                base.opacity = dim
                base.draw(run)
            }
            guard lit > 0, let first = row.first, let last = row.last else { continue }
            let box = first.typographicBounds.rect.union(last.typographicBounds.rect)
            let rowWidth = row.reduce(CGFloat(0)) { $0 + max(0, $1.typographicBounds.rect.width) }
            let amount = min(rowWidth, max(0, distance - traversed))
            traversed += rowWidth
            guard amount > 0 else { continue }
            var white = context
            white.opacity = lit
            if amount < rowWidth {
                let edge = box.minX + amount
                let feather: CGFloat = min(14, amount)
                white.clipToLayer { mask in
                    mask.fill(Path(box.insetBy(dx: -4, dy: -8)),
                              with: .linearGradient(Gradient(colors: [.black, .clear]),
                                                    startPoint: CGPoint(x: edge - feather, y: 0),
                                                    endPoint: CGPoint(x: edge + 1, y: 0)))
                }
            }
            for run in row { white.draw(run) }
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
            .padding(.horizontal, 32)
            ScrollViewReader { scroll in
            List {
                if !player.history.isEmpty {
                    Section {
                        ForEach(player.history.suffix(20)) { row($0) }
                    } header: {
                        Text("History").font(.headline).foregroundStyle(.white).textCase(nil).padding(.leading, 16)
                    }
                    .listRowBackground(Color.clear)
                }
                Section {
                    VStack(alignment: .leading) {
                        Text("Continue Playing").font(.headline)
                        if let from = player.upcoming.first?.source?.title { Text("From \(from)").font(.footnote).opacity(0.65) }
                    }
                    .listRowSeparator(.hidden)
                    .listRowInsets(EdgeInsets(top: 6, leading: 32, bottom: 4, trailing: 32))
                    .id("next")
                    ForEach(player.upcoming) { row($0, movable: true) }
                        .onMove { from, to in if let first = from.first { player.move(first, to: to) } }
                        .onDelete { $0.map { player.upcoming[$0] }.forEach(player.remove) }
                }
                .listRowBackground(Color.clear)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .mask(LinearGradient(stops: [.init(color: .black, location: 0.85), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
            // What played before waits above, a pull away.
            .onAppear { scroll.scrollTo("next", anchor: .top) }
            .accessibilityIdentifier("queue")
            }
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
                Artwork(url: entry.track.thumbnail, size: 48, radius: 5)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        Text(entry.track.title)
                        if entry.track.explicit { ExplicitBadge() }
                    }
                    Text(entry.track.artistLine).font(.footnote).opacity(0.65)
                }
                .lineLimit(1)
                Spacer(minLength: 0)
                if movable { Image(systemName: "line.3.horizontal").opacity(0.5).accessibilityHidden(true) }
            }
            .contentShape(.rect)
        }
        .listRowSeparator(.hidden)
        .listRowInsets(EdgeInsets(top: 5, leading: 32, bottom: 5, trailing: 32))
    }
}
