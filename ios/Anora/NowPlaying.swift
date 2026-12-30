import AVKit
import MediaPlayer
import SwiftUI
import UIKit

// Sizes and timings here are measured from recordings of Apple Music on iOS 26.

/// Whether a finger is on a control, and when one last was.
@MainActor enum Touch {
    static var busy = false { didSet { last = .now } }
    static var last = Date.now
}

/// The player's movements, fitted to the recordings frame by frame.
private enum Motion {
    /// The card between the mini player and the screen.
    static let card = Animation.spring(duration: 0.35, bounce: 0)
    /// The way down, a little below the mini player's place and back up to it. `speed`, in ways per second, is the finger's if it flung the card.
    static func fall(_ speed: Double) -> Animation { .interpolatingSpring(duration: 0.34, bounce: 0.2, initialVelocity: speed) }
    /// The cover between its big and its small place, and all that goes with it.
    static let panel = Animation.spring(duration: 0.3, bounce: 0)
    static let controls = Animation.spring(duration: 0.365, bounce: 0)
    static let controlsFade = Animation.spring(duration: 0.2, bounce: 0)
    static let leave = Animation.linear(duration: 0.11).delay(0.05)
    static let arrive = Animation.linear(duration: 0.12).delay(0.09)
}

/// The cover's jump when the music starts, and its sinking back when it stops.
private struct Beat: CustomAnimation {
    var playing: Bool

    func animate<V: VectorArithmetic>(value: V, time: TimeInterval, context: inout AnimationContext<V>) -> V? {
        guard time < 1.05 else { return nil }
        return value.scaled(by: playing ? jump(time) : sink(time))
    }

    /// A bouncy spring whose clock itself eases in and out.
    private func jump(_ time: Double) -> Double {
        Spring(duration: 0.51, bounce: 0.42).value(target: 1, initialVelocity: 0, time: 1.05 * UnitCurve.easeInOut.value(at: time / 1.05))
    }

    /// A spring without bounce, after a target that takes a tenth of a second to get there.
    private func sink(_ time: Double) -> Double {
        let ramp = 0.103, w = 2 * Double.pi / 0.434
        func sum(_ t: Double) -> Double { t <= 0 ? 0 : t - 2 / w + exp(-w * t) * (t + 2 / w) }
        return (sum(time) - sum(time - ramp)) / ramp
    }
}

/// Now Playing as a card: it grows out of the mini player, follows the finger
/// down at full size, and folds back into the mini player when let go.
struct PlayerCard: View {
    @Environment(Router.self) private var router
    @State private var folded = true
    @State private var pull: CGFloat = 0
    /// Lying at the mini player's height. Apart from `folded`, because the card bounces only up and down.
    @State private var down = true
    /// How fast the finger let go, if it flung the card.
    @State private var flung: CGFloat = 0
    /// Nothing but the mini player left to see, which is there again beneath.
    @State private var gone = false

    var body: some View {
        GeometryReader { safe in
            let insets = safe.safeAreaInsets
            let full = CGSize(width: safe.size.width + insets.leading + insets.trailing, height: safe.size.height + insets.top + insets.bottom)
            let mini = router.miniFrame(in: full)
            let miniGone = Animation.linear(duration: 0.1).delay(0.065), glassGone = Animation.linear(duration: 0.1).delay(0.35)
            // Open it is square, as the screen's own corners cut it. Pulled down, its upper corners round off.
            let upper = folded ? mini.height / 2 : min(40, pull * 2), lower = folded ? mini.height / 2 : 0
            let shape = UnevenRoundedRectangle(topLeadingRadius: upper, bottomLeadingRadius: lower, bottomTrailingRadius: lower, topTrailingRadius: upper, style: .continuous)
            ZStack(alignment: .topLeading) {
                Color.black.opacity(folded ? 0 : 0.35 * max(0, 1 - pull / full.height))
                ZStack(alignment: .topLeading) {
                    NowPlayingView(folded: folded, mini: mini.height, insets: insets).frame(width: full.width, height: full.height)
                    MiniRow(inline: mini.width < full.width * 0.75, cover: false)
                        .frame(width: mini.width, height: mini.height)
                        // There at once when the card is let go, and gone before it is up.
                        .animation(folded ? Animation.linear(duration: 0.03) : miniGone) { $0.opacity(folded ? 1 : 0) }
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
                .frame(width: folded ? mini.width : full.width, height: folded ? mini.height : full.height, alignment: .topLeading)
                .clipShape(shape)
                // The mini player's own glass. Under the finished backdrop it would only cost work.
                .background {
                    Color.clear.glassEffect(.regular, in: shape)
                        .animation(folded ? nil : glassGone) { $0.opacity(folded ? 1 : 0) }
                }
                .contentShape(.rect)
                .gesture(CardPan { pan in follow(pan, height: full.height) })
                .offset(x: folded ? mini.minX : 0)
                .modifier(Falling(y: down ? mini.minY : pull, rest: mini.minY))
                .opacity(gone ? 0 : 1)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .ignoresSafeArea()
            .onChange(of: router.nowPlaying) { _, open in
                guard !open else { return }
                withAnimation(Motion.card) { folded = true }
                withAnimation(Motion.fall(flung / max(1, mini.minY - pull))) { down = true }
                Task { @MainActor in
                    // All but down: the mini player takes over and springs back by itself.
                    try? await Task.sleep(for: .milliseconds(300))
                    router.showMini()
                    withAnimation(.linear(duration: 0.1)) { gone = true }
                    try? await Task.sleep(for: .milliseconds(320))
                    router.playerFolded()
                }
            }
        }
        .task {
            Touch.busy = false
            router.hideMini()
            withAnimation(Motion.card) {
                folded = false
                down = false
            }
        }
        .accessibilityAction(.escape) { router.hidePlayer() }
        .modifier(ProblemAlert(active: true))
    }

    private func follow(_ pan: UIPanGestureRecognizer, height: CGFloat) {
        guard router.nowPlaying else { return }
        let window = pan.view?.window
        let speed = pan.velocity(in: window).y
        switch pan.state {
        case .began: pan.setTranslation(.zero, in: window)
        case .changed: pull = max(0, pan.translation(in: window).y)
        case .ended where pull + speed * 0.15 > height * 0.3:
            flung = speed > 600 ? speed : 0
            router.hidePlayer()
        default: withAnimation(Motion.card) { pull = 0 }
        }
    }
}

/// The card's height on the screen. The mini player beneath is carried along.
private struct Falling: ViewModifier, Animatable {
    var y: CGFloat
    var rest: CGFloat
    @Environment(Router.self) private var router

    var animatableData: CGFloat {
        get { y }
        set { y = newValue }
    }

    func body(content: Content) -> some View {
        let _ = router.carryMini(by: y - rest)
        content.offset(y: y)
    }
}

/// A finger moving down, or sideways, anywhere but on a control or a list.
struct CardPan: UIGestureRecognizerRepresentable {
    var sideways = false
    var moved: (UIPanGestureRecognizer) -> Void

    final class Judge: NSObject, UIGestureRecognizerDelegate {
        let sideways: Bool

        init(sideways: Bool) { self.sideways = sideways }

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
            return sideways ? abs(speed.x) > abs(speed.y) : speed.y > abs(speed.x)
        }
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Judge { Judge(sideways: sideways) }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.maximumNumberOfTouches = 1
        pan.delegate = context.coordinator
        return pan
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) { moved(recognizer) }
}

/// What the mini player hasn't got comes with the card and leaves with it, a beat behind.
private struct Unfold: ViewModifier {
    var folded: Bool
    var backdrop = false

    func body(content: Content) -> some View {
        let away: Animation = backdrop ? .linear(duration: 0.11).delay(0.045) : .linear(duration: 0.15).delay(0.08)
        let here: Animation = backdrop ? .linear(duration: 0.17).delay(0.11) : .linear(duration: 0.16).delay(0.055)
        content.animation(folded ? away : here) { $0.opacity(folded ? 0 : 1) }
    }
}

/// The stage with the controls below it. When those leave, the stage grows into their place.
private struct PlayerLayout: Layout {
    /// 1 with the controls, 0 without.
    var shown: CGFloat

    var animatableData: CGFloat {
        get { shown }
        set { shown = newValue }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { proposal.replacingUnspecifiedDimensions() }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 2 else { return }
        let controls = subviews[1].sizeThatFits(ProposedViewSize(width: bounds.width, height: nil)).height
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: max(0, bounds.height - controls * shown)))
        subviews[1].place(at: CGPoint(x: bounds.minX, y: bounds.maxY - controls), proposal: ProposedViewSize(width: bounds.width, height: controls))
    }
}

/// Adds its white to the backdrop as light, so everything dim takes on the backdrop's colour.
private struct Light: ViewModifier {
    func body(content: Content) -> some View { content.compositingGroup().blendMode(.plusLighter) }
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
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var panel = Panel.none
    /// Under the lyrics the controls leave after a while.
    @State private var controls = true
    /// How far the queue has carried the playing song from its place.
    @State private var carried: CGFloat = 0
    @State private var editing: TrackEditRequest?
    @State private var choosingDevice = false
    /// The name and the cover move as one when the cover is swiped.
    @State private var strip = SongStrip()
    private let margin: CGFloat = 32
    /// What the big title takes from the stage, below the cover.
    private let titleRoom: CGFloat = 89

    var body: some View {
        content.sheet(item: $editing) { request in EditTrackView(track: request.track) }
    }

    private var content: some View {
        let away = !controls && panel == .lyrics
        return VStack(spacing: 0) {
            Button(action: router.hidePlayer) {
                Capsule().fill(.white.opacity(0.27)).frame(width: 60, height: 4).padding(.top, 7).frame(maxWidth: .infinity, minHeight: 28, alignment: .top).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .modifier(Unfold(folded: folded))
            .modifier(Light())
            .accessibilityLabel("Close")
            .accessibilityIdentifier("close-player")
            // An immersive cover reaches up beneath it.
            .zIndex(1)
            PlayerLayout(shown: away ? 0 : 1) {
                GeometryReader { stage($0.size) }
                // The rows leave by different ways, so they close up on each other.
                VStack(spacing: 0) {
                    Scrubber().padding(.horizontal, 8).offset(y: away ? 224 : 0)
                    transport.padding(.top, 26.17).offset(y: away ? 180 : 0)
                    VolumeRow().padding(.horizontal, 8).padding(.top, 39.17).offset(y: away ? 132 : 0)
                    bottom.padding(.top, 16.5).offset(y: away ? 42 : 0)
                }
                .padding(.horizontal, 24)
                .padding(.top, 19)
                .animation(away ? Motion.controlsFade : Motion.controls) { $0.opacity(away ? 0 : 1) }
                .modifier(Unfold(folded: folded))
                .modifier(Light())
                .allowsHitTesting(!away)
                .accessibilityHidden(away)
            }
        }
        .padding(insets)
        .buttonStyle(Pressable())
        .foregroundStyle(.white)
        .background { Backdrop(url: player.track?.thumbnail).modifier(Unfold(folded: folded, backdrop: true)) }
        .environment(\.colorScheme, .dark)
    }

    // MARK: Cover, title and panels

    /// Everything above the controls. The cover is one view that flies between its two places,
    /// and whatever comes or goes meanwhile hangs from its lower edge.
    private func stage(_ size: CGSize) -> some View {
        let compact = panel != .none
        let big = max(100, min(size.width - 48, size.height - titleRoom)) * (player.playing ? 1 : 0.73)
        // From the small cover's lower edge to the big one's.
        let fall = (immersive ? size.height - titleRoom : (size.height - titleRoom) / 2 + big / 2) - 76.5
        let shift = panel == .queue ? carried : 0
        // Carried off by the queue, the song goes under the edges of the stage.
        let edges = Rectangle().padding(.horizontal, -60).padding(.vertical, shift == 0 ? -400 : 0)
        return ZStack {
            if compact { panels(fall) }

            ZStack {
                if compact {
                    title(large: false)
                        .frame(height: 72)
                        .padding(.leading, margin + 84)
                        .padding(.trailing, margin)
                        .padding(.top, 7.5)
                        .frame(maxHeight: .infinity, alignment: .top)
                        .modifier(Unfold(folded: folded))
                        .transition(hanging(fall))
                } else {
                    title(large: true)
                        .padding(.horizontal, margin)
                        .padding(.bottom, 1.5)
                        .frame(maxHeight: .infinity, alignment: .bottom)
                        .modifier(Unfold(folded: folded))
                        .transition(hanging(-fall))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .offset(y: shift)
            .mask { edges }
            .modifier(Light())

            cover(size, big).offset(y: shift).mask { edges }
        }
    }

    private func panels(_ fall: CGFloat) -> some View {
        ZStack {
            switch panel {
            case .none: EmptyView()
            case .lyrics:
                ZStack {
                    LyricsView(lyrics: player.lyrics, loading: player.lyricsLoading, controls: $controls).id(player.track?.videoId).transition(.opacity)
                }
                .animation(.easeOut(duration: 0.3), value: player.track?.videoId)
                .padding(.top, 86)
                .transition(.opacity)
            case .queue:
                // On its way out it would report where its rows went.
                QueueView(carried: Binding { carried } set: { if panel == .queue { carried = $0 } }).transition(.opacity)
            }
        }
        .modifier(Unfold(folded: folded))
        // Light on the backdrop: dim words are as readable over a bright cover as over a dark one.
        .blendMode(panel == .lyrics ? .plusLighter : .normal)
        .transition(hanging(fall))
    }

    private var immersive: Bool {
        let choices = library.mobile.choices
        guard choices.immersive ?? false else { return false }
        let onlyMoving = (choices.immersiveMoving ?? false) && (choices.movingCovers ?? false)
        return !onlyMoving || player.film != nil
    }

    private func cover(_ size: CGSize, _ big: CGFloat) -> some View {
        let compact = panel != .none
        let wide = immersive && !compact && !folded
        // From the stage's top up to the screen's.
        let above = insets.top + 28
        let side: CGFloat = folded ? 30 : compact ? 72 : wide ? size.width : big
        // On a short screen it is cut off above the title.
        let tall: CGFloat = wide ? min(side, above + size.height - titleRoom) : side
        let shape = RoundedRectangle(cornerRadius: wide ? 0 : compact || folded ? 6 : 10, style: .continuous)
        let x = folded ? 31 : compact ? margin + 36 : size.width / 2
        // Folded, it lies in the middle of the mini player's place for it; the stage starts under the close bar.
        let y: CGFloat = folded ? mini / 2 - above : compact ? 40.5 : wide ? tall / 2 - above : (size.height - titleRoom) / 2
        let alone = compact || folded
        let songs = strip.covers.items(or: player.track).filter { !alone || $0.id == strip.covers.at }
        return Button { if compact { show(.none) } } label: {
            ReelRow(turn: strip.covers.turn, at: strip.covers.at, items: songs, span: size.width) { track, current in
                Cover(url: track?.thumbnail)
                    .overlay {
                        if current, !folded, !still, let film = player.film, film.album == track?.filmAlbum {
                            Film(file: film.file).id(film.file).allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                    // Keeps the clock readable over a bright cover.
                    .overlay(alignment: .top) {
                        LinearGradient(colors: [.black.opacity(0.35), .clear], startPoint: .top, endPoint: .bottom).frame(height: above).opacity(wide ? 1 : 0)
                    }
                    .frame(width: side, height: tall)
                    .clipShape(shape)
                    .mask { LinearGradient(stops: [.init(color: .black, location: 0.6), .init(color: .black.opacity(wide ? 0 : 1), location: 1)], startPoint: .top, endPoint: .bottom) }
                    // Cast by a plain shape, which is far cheaper than by a picture.
                    .background { shape.fill(.black.opacity(wide ? 0 : 1)).shadow(color: .black.opacity(folded ? 0 : compact ? 0.15 : 0.35), radius: compact ? 6 : 24, y: compact ? 2 : 12) }
            }
            .frame(width: side, height: tall)
        }
        .buttonStyle(.plain)
        .allowsHitTesting(compact)
        .overlay {
            if !alone {
                Color.clear.contentShape(.rect)
                    .modifier(SwipesCover(strip: strip, span: size.width))
                    .accessibilityHidden(true)
            }
        }
        .accessibilityHidden(!compact)
        .accessibilityLabel("Show artwork")
        .position(x: x, y: y)
        .animation(Animation(Beat(playing: player.playing)), value: player.playing)
    }

    private func hanging(_ way: CGFloat) -> AnyTransition {
        .asymmetric(insertion: .offset(y: way).combined(with: .opacity.animation(Motion.arrive)),
                    removal: .offset(y: way).combined(with: .opacity.animation(Motion.leave)))
    }

    private func show(_ new: Panel) {
        withAnimation(Motion.panel) {
            controls = true
            carried = 0
            panel = panel == new ? .none : new
        }
    }

    private func title(large: Bool) -> some View {
        HStack(spacing: 16) {
            SongName(style: large ? .large : .compact, shared: strip)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let track = player.track {
                let saved = library.has(track)
                Button(saved ? "Remove from Library" : "Add to Library", systemImage: saved ? "star.fill" : "star") {
                    withAnimation { library.toggle(track) }
                }
                .contentTransition(.symbolEffect(.replace))
                .modifier(RoundButton(bare: large))
                Menu { TrackMenu(track: track, edit: { editing = TrackEditRequest(track: track) }) } label: { Label("More", systemImage: "ellipsis").modifier(RoundButton(bare: large)) }.buttonStyle(.plain)
            }
        }
    }

    // MARK: Buttons

    private var transport: some View {
        HStack(spacing: 39) {
            SkipButton(name: "Back", back: true, action: player.back)
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill", action: player.toggle)
                .font(.system(size: 49))
                .contentTransition(.symbolEffect(.replace.downUp))
                .accessibilityIdentifier("play-pause")
            SkipButton(name: "Next", action: player.next).accessibilityIdentifier("next-song")
        }
        .labelStyle(.iconOnly)
        .buttonStyle(TransportStyle())
    }

    private var bottom: some View {
        HStack(alignment: .top, spacing: 0) {
            toggle("Lyrics", panel == .lyrics ? "quote.bubble.fill" : "quote.bubble", 20, .lyrics).frame(maxWidth: .infinity)
            Button { choosingDevice = true } label: {
                VStack(spacing: 0) {
                    Image(systemName: player.state.device != nil ? "desktopcomputer" : player.output?.icon ?? "airplay.audio")
                        .font(.system(size: 20, weight: .medium))
                        .frame(width: 44, height: 40)
                    Text(player.state.device ?? player.output?.name ?? " ").font(.caption2.weight(.medium)).lineLimit(1).padding(.top, 6)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .opacity(0.55)
            .frame(maxWidth: .infinity)
            .accessibilityLabel("Play On")
            .accessibilityIdentifier("devices")
            .sheet(isPresented: $choosingDevice) { DevicesView() }
            toggle("Queue", "list.bullet", 20.5, .queue)
                .overlay(alignment: .topTrailing) {
                    if panel != .queue, let mode = player.state.shuffle ? "shuffle" : player.state.repeat == "one" ? "repeat.1" : player.state.repeat == "all" ? "repeat" : nil {
                        Image(systemName: mode).font(.system(size: 9, weight: .bold)).padding(4).background(.white.opacity(0.2), in: .circle)
                    }
                }
                .frame(maxWidth: .infinity)
        }
        // The device's name reaches a little under the safe area.
        .padding(.bottom, -7)
    }

    /// Lit up, the icon is cut out of a pale disc.
    private func toggle(_ name: String, _ icon: String, _ size: CGFloat, _ which: Panel) -> some View {
        let on = panel == which
        return Button { show(which) } label: {
            ZStack {
                Circle().frame(width: 34, height: 34).opacity(on ? 1 : 0)
                Image(systemName: icon).font(.system(size: size, weight: .semibold)).scaleEffect(on ? 0.85 : 1).blendMode(on ? .destinationOut : .normal)
            }
            .compositingGroup()
            .opacity(on ? 0.65 : 0.44)
            .frame(width: 44, height: 40)
            .contentShape(.rect)
        }
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct RoundButton: ViewModifier {
    /// Beside the big title the icons are larger, without a disc.
    var bare: Bool

    func body(content: Content) -> some View {
        content.labelStyle(.iconOnly).font(.system(size: bare ? 19.8 : 16, weight: .semibold)).frame(width: 32, height: 32).background(.white.opacity(bare ? 0 : 0.12), in: .circle).contentShape(.circle)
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

/// A cover as a silent film going round, over the still one.
private struct Film: UIViewRepresentable {
    var file: String

    final class Screen: UIView {
        private let player = AVQueuePlayer()
        private var looper: AVPlayerLooper?

        override class var layerClass: AnyClass { AVPlayerLayer.self }

        func show(_ file: String) {
            looper = AVPlayerLooper(player: player, templateItem: AVPlayerItem(url: URL(filePath: file)))
            player.isMuted = true
            // Else the screen would never lock, and AirPlay would take the cover to the television.
            player.preventsDisplaySleepDuringVideoPlayback = false
            player.allowsExternalPlayback = false
            player.audiovisualBackgroundPlaybackPolicy = .pauses
            let film = layer as? AVPlayerLayer
            film?.videoGravity = .resizeAspectFill
            film?.player = player
            NotificationCenter.default.addObserver(self, selector: #selector(resume), name: UIApplication.didBecomeActiveNotification, object: nil)
            player.play()
        }

        @objc private func resume() { player.play() }
    }

    func makeUIView(context: Context) -> Screen {
        let screen = Screen()
        screen.show(file)
        return screen
    }

    func updateUIView(_ screen: Screen, context: Context) {}
}

/// A disc appears under the finger and the icon shrinks into it, then springs back a little too far.
struct TransportStyle: ButtonStyle {
    var side: CGFloat = 68
    var disc = 0.1

    func makeBody(configuration: Configuration) -> some View {
        let down = configuration.isPressed
        configuration.label
            .scaleEffect(down ? 0.86 : 1)
            .animation(down ? .spring(duration: 0.25, bounce: 0) : .spring(duration: 0.37, bounce: 0.6), value: down)
            .frame(width: side, height: side)
            .background {
                Circle().fill(.white).opacity(down ? disc : 0).animation(down ? .linear(duration: 0.02) : .easeOut(duration: 0.3), value: down)
            }
            .contentShape(.circle)
            .onChange(of: down) { Touch.busy = $1 }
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
            // As a SwiftUI background it would reach under the status bar, and show black around the card's corners.
            plate.backgroundColor = .black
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
            fade.duration = 0.3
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
    var light = 0.44
    /// How the light part gets to a new value. With one, a flick also carries it on.
    var glide: Animation?
    @Binding var held: Double?
    /// How hard it is pushed past an end, from -1 to 1.
    var push: Binding<Double> = .constant(0)
    var moved: @MainActor (Double) -> Void = { _ in }
    var released: @MainActor (Double) -> Void = { _ in }
    @State private var start = 0.0
    @State private var width: CGFloat = 1
    /// Also turns false when the system takes the touch away.
    @GestureState private var touching = false

    var body: some View {
        let full = min(1, max(0, held ?? value))
        let reach = Self.reach(held: held != nil, push: push.wrappedValue)
        Capsule()
            .fill(.white.opacity(0.175))
            .overlay {
                Rectangle().fill(.white.opacity(held == nil ? light : 1))
                    .animation(held == nil ? glide : nil) { $0.scaleEffect(x: full, anchor: .leading) }
            }
            .clipShape(.capsule)
            .frame(height: (held == nil ? 7 : 16) - 3.6 * abs(push.wrappedValue))
            .padding(.leading, -reach.left)
            .padding(.trailing, -reach.right)
            .animation(.spring(duration: 0.3, bounce: 0.2), value: held == nil)
            .frame(height: 30)
            .contentShape(.rect)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = max(1, $0) }
            .gesture(DragGesture(minimumDistance: 0).updating($touching) { _, state, _ in state = true }.onChanged { drag in
                if held == nil { start = value }
                Touch.busy = true
                let raw = start + drag.translation.width / width
                let new = min(1, max(0, raw))
                held = new
                let past = (raw - new) * width
                push.wrappedValue = past / (abs(past) + 60)
                if drag.translation.width != 0 { moved(new) }
            }.onEnded { drag in
                guard glide != nil, drag.translation.width != 0 else { return }
                let last = min(1, max(0, start + drag.translation.width / width)), coast = min(1, max(0, start + drag.predictedEndTranslation.width / width))
                if coast != last { moved(coast) }
            })
            .onChange(of: touching) {
                guard !touching else { return }
                Touch.busy = false
                push.wrappedValue = 0
                guard let last = held else { return }
                if abs(last - start) > 0.0001 { released(last) }
                held = nil
            }
    }

    /// How far its ends reach beyond their places. Pushed past an end it moves that way, thinner and longer.
    static func reach(held: Bool, push: Double) -> (left: CGFloat, right: CGFloat) {
        let swell = held ? 7.5 : 0
        return (swell - (push < 0 ? 12.8 : 4.7) * push, swell + (push > 0 ? 12.8 : 4.7) * push)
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
                Bar(value: position / duration, light: 0.32, held: $held, released: { player.seek(to: $0 * duration) })
                HStack {
                    Text(time(position))
                    Spacer()
                    Text("\u{2212}" + time(max(0, player.duration - position)))
                }
                .font(.system(size: 12.3, weight: .medium))
                .monospacedDigit()
                .opacity(held == nil ? 0.24 : 0.9)
                .padding(.top, -1.15)
                .padding(.bottom, -0.48)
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
/// slider, so that one sits unseen behind the app and is moved along.
@MainActor @Observable
private final class Volume {
    static let shared = Volume()
    private(set) var level = Double(AVAudioSession.sharedInstance().outputVolume)
    @ObservationIgnored let system = MPVolumeView(frame: CGRect(x: 0, y: 0, width: 200, height: 30))
    /// The phone's buttons pushing past an end, as `Bar.push`.
    private(set) var push = 0.0
    @ObservationIgnored private var watch: NSKeyValueObservation?
    @ObservationIgnored private var told = AVAudioSession.sharedInstance().outputVolume
    @ObservationIgnored private var press: Int?
    @ObservationIgnored private var letGo: Task<Void, Never>?

    private init() {
        system.accessibilityElementsHidden = true
        // shortcut: the only word of a press that changes nothing is this unofficial one. Should iOS drop it, the bar just doesn't stretch.
        NotificationCenter.default.addObserver(forName: Notification.Name("SystemVolumeDidChange"), object: nil, queue: .main) { note in
            guard note.userInfo?["Reason"] as? String == "ExplicitVolumeChange", let new = note.userInfo?["Volume"] as? Float else { return }
            let number = note.userInfo?["SequenceNumber"] as? Int
            Task { @MainActor in Volume.shared.pressed(new, number) }
        }
        watch = AVAudioSession.sharedInstance().observe(\.outputVolume, options: .new) { _, change in
            guard let new = change.newValue else { return }
            Task { @MainActor in Volume.shared.level = Double(new) }
        }
    }

    /// `number` counts the presses, as each may be told twice.
    private func pressed(_ new: Float, _ number: Int?) {
        if let number, number == press { return }
        press = number
        defer { told = new }
        guard new == told, new <= 0 || new >= 1, !Touch.busy else { return }
        withAnimation(.spring(duration: 0.28, bounce: 0)) { push = new >= 1 ? 1 : -1 }
        letGo?.cancel()
        letGo = Task {
            try? await Task.sleep(for: .milliseconds(200))
            if !Task.isCancelled { withAnimation(.spring(duration: 0.52, bounce: 0)) { push = 0 } }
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
    /// The finger's push past an end.
    @State private var pull = 0.0
    @State private var lows = 0
    @State private var highs = 0
    private let volume = Volume.shared
    @Environment(Player.self) private var player

    private var level: Double { player.state.device != nil ? player.state.volume ?? 1 : volume.level }
    private func set(_ new: Double) { if player.state.device != nil { player.setVolume(new) } else { volume.set(new) } }

    var body: some View {
        let push = held == nil && pull == 0 ? volume.push : pull
        let reach = Bar.reach(held: held != nil, push: push)
        HStack(spacing: 11) {
            icon("speaker.fill", hits: lows, x: -reach.left)
            Bar(value: level, glide: .spring(duration: 0.29, bounce: 0), held: $held, push: Binding { push } set: { pull = $0 }, moved: set)
            icon("speaker.wave.3.fill", hits: highs, x: reach.right)
        }
        .font(.system(size: 14.2))
        .background { SystemVolume().allowsHitTesting(false).accessibilityHidden(true) }
        .onChange(of: held ?? level) { old, new in
            if new <= 0, old > 0 { lows += 1 }
            if new >= 1, old < 1 { highs += 1 }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Volume")
        .accessibilityIdentifier("volume")
        .accessibilityValue(level.formatted(.percent.precision(.fractionLength(0))))
        .accessibilityAdjustableAction { set(min(1, max(0, level + ($0 == .increment ? 0.0625 : -0.0625)))) }
    }

    /// Goes along with its end of the bar, and jumps when the volume gets to that end.
    private func icon(_ name: String, hits: Int, x: CGFloat) -> some View {
        Image(systemName: name)
            .foregroundStyle(.white.opacity(held == nil ? 0.44 : 1))
            .keyframeAnimator(initialValue: 1.0, trigger: hits) { $0.scaleEffect($1) } keyframes: { _ in
                KeyframeTrack {
                    CubicKeyframe(1.27, duration: 0.18)
                    CubicKeyframe(0.9, duration: 0.24)
                    CubicKeyframe(1.0, duration: 0.14)
                }
            }
            .offset(x: x)
            .animation(.spring(duration: 0.3, bounce: 0.2), value: held == nil)
    }
}

/// Puts the system's slider into the window, behind everything. While it is there iOS shows no
/// volume bar of its own; made nearly transparent inside the player, it didn't count.
private struct SystemVolume: UIViewRepresentable {
    final class Spot: UIView {
        override func didMoveToWindow() {
            super.didMoveToWindow()
            if let window {
                window.insertSubview(Volume.shared.system, at: 0)
                Volume.shared.system.center = CGPoint(x: window.bounds.midX, y: window.bounds.midY)
            } else {
                Volume.shared.system.removeFromSuperview()
            }
        }
    }

    func makeUIView(context: Context) -> Spot { Spot() }
    func updateUIView(_ view: Spot, context: Context) {}
}

struct RoutePicker: UIViewRepresentable {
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
    @Environment(Library.self) private var library
    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var current: Int?
    /// How many lines are built: a whole song at once would hold up the screen.
    @State private var built = 0
    /// While the listener scrolls, the lyrics hold still and lose their blur.
    @State private var browsing = false
    @State private var dragging = false
    @State private var scroll = ScrollPosition(edge: .top)
    /// The first line of the last glide, and how far all glides together have gone.
    @State private var pivot = 0
    @State private var gone: CGFloat = 0
    @State private var places = Places()
    /// How far from the top the sung line rests.
    private let rest: CGFloat = 57
    /// The controls leave, and the blur returns, this long after the last touch.
    private let patience = 4.0

    /// Where things are; nothing has to redraw when it changes.
    private final class Places {
        /// Of the lines without their adlibs, which only the lit lines show.
        var heights: [Int: CGFloat] = [:]
        var offset: CGFloat = 0
        /// Where the last glide ends, unless the listener has scrolled since.
        var target: CGFloat?
        var lastGlide = Date.distantPast
        var browsingUntil = Date.distantPast
        /// The page has to go to the sung line even if that hasn't changed.
        var owed = true
    }

    var body: some View {
        let choices = library.mobile.choices
        if let lyrics {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    let first = Self.first(current, lyrics)
                    ForEach(Array(lyrics.lines.prefix(built).enumerated()), id: \.offset) { i, line in
                        let active = !lyrics.synced || current.map { first...max(first, $0) ~= i } ?? false
                        // How many lines away from the light.
                        let away = CGFloat(i < first ? first - i : i - (current ?? 0))
                        let haze: CGFloat = active || browsing || !choices.dimLyrics ? 0 : min(4, 0.9 + away * 0.4)
                        let light: Animation = browsing ? .easeOut(duration: 0.2) : Glide.light
                        Button {
                            player.seek(to: line.start / 1000)
                            places.browsingUntil = .distantPast
                            places.owed = true
                            reveal()
                        } label: {
                            LineView(line: line, until: !lyrics.synced ? line.start : i + 1 < lyrics.lines.count ? lyrics.lines[i + 1].start : line.start + 4000,
                                     active: active,
                                     size: choices.lyricsSize == "small" ? 28 : choices.lyricsSize == "large" ? 40 : 34, letters: choices.letters, guesses: choices.guessWords ?? true, bounces: choices.lyricsStyle != "slide" && !still) { places.heights[i] = $0 }
                        }
                        .buttonStyle(.plain)
                        .disabled(!lyrics.synced)
                        .animation(light) { $0.blur(radius: haze) }
                        // A line dims at once with the blur, but takes longer to light up.
                        .animation(active && !browsing ? Glide.brighten : light) { $0.opacity(active || browsing || !choices.dimLyrics ? 1 : 0.385) }
                        .modifier(Trailing(line: i, pivot: pivot, gone: gone))
                    }
                    if built >= lyrics.lines.count { Text("Lyrics from \(lyrics.label)").font(.footnote).opacity(0.5) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 32)
                .padding(.top, rest)
                // Room for the last line to reach its place.
                .padding(.bottom, lyrics.synced ? 460 : 60)
                .contentShape(.rect)
                .onTapGesture(perform: reveal)
            }
            .scrollPosition($scroll)
            .scrollIndicators(.hidden)
            .mask(LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.1), .init(color: .black, location: 0.82), .init(color: .clear, location: 1)],
                                 startPoint: .top, endPoint: .bottom))
            .opacity(built > 0 ? 1 : 0)
            .animation(.easeOut(duration: 0.35), value: built > 0)
            .onScrollPhaseChange { _, phase in
                dragging = phase == .interacting
                // Rolling on after the finger counts as scrolling still.
                if dragging || phase == .decelerating { places.browsingUntil = .now + patience }
                guard dragging else { return }
                Touch.last = .now
                places.target = nil
                withAnimation(.easeOut(duration: 0.2)) { browsing = true }
            }
            .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { old, new in
                places.offset = new
                // Reading on puts the controls away, going back brings them.
                guard dragging, abs(new - old) > 3 else { return }
                if new < old { reveal() } else if controls, !voiceOver { withAnimation(Motion.controls) { controls = false } }
            }
            .task {
                await build(lyrics)
                if lyrics.synced { await follow(lyrics) }
            }
            .accessibilityIdentifier("lyrics")
        } else if loading {
            Waiting()
        } else if !choices.showLyrics {
            ContentUnavailableView("Lyrics Are Off", systemImage: "quote.bubble", description: Text("Turn them on in Settings, at the top of Home."))
        } else {
            ContentUnavailableView("No Lyrics", systemImage: "quote.bubble", description: Text("Nobody has written down this song's words yet."))
        }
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

    /// What can be seen first, once the cover has landed, and the rest bit by bit.
    private func build(_ lyrics: Lyrics) async {
        let early = 0.3 - Date.now.timeIntervalSince(player.changedAt)
        if early > 0 { try? await Task.sleep(for: .seconds(early)) }
        if lyrics.synced { current = Self.line(at: player.position() * 1000, in: Self.starts(lyrics)) }
        built = min(lyrics.lines.count, (current ?? 0) + 8)
        while built < lyrics.lines.count, !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(80))
            built = min(lyrics.lines.count, built + 5)
        }
    }

    private func reveal() {
        Touch.last = .now
        if !controls { withAnimation(Motion.controls) { controls = true } }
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
        var first = true
        places.owed = true
        while !Task.isCancelled {
            let new = Self.line(at: player.position() * 1000, in: starts)
            if browsing, !dragging, places.browsingUntil < .now {
                // The page stays where it was put until the next line.
                withAnimation(.easeOut(duration: 0.2)) { browsing = false }
            }
            if browsing {
                if new != current { withAnimation(Glide.curve) { current = new } }
            } else if places.owed || new != current {
                places.owed = !bring(new, of: lyrics, jump: first)
                if !places.owed { first = false }
            }
            // Not on top of a line change: one thing moves at a time.
            let resting = places.lastGlide + Glide.length < .now
            if resting, controls, !dragging, player.playing, !voiceOver, !Touch.busy, Touch.last + patience < .now { withAnimation(Motion.controls) { controls = false } }
            try? await Task.sleep(for: .milliseconds(25))
        }
    }

    /// False while the lines before it aren't laid out yet.
    private func bring(_ new: Int?, of lyrics: Lyrics, jump: Bool) -> Bool {
        let line = Self.first(new, lyrics)
        // Counted up rather than measured: during a glide the lines are still on their way.
        var target: CGFloat? = line < built ? 0 : nil
        for i in 0..<line where !lyrics.lines[i].text.isEmpty { target = places.heights[i].flatMap { height in target.map { $0 + height } } }
        guard let target else {
            if new != current { withAnimation(Glide.curve) { current = new } }
            return false
        }
        let distance = target - (places.target ?? places.offset)
        if jump || still || abs(distance) >= 1000 {
            current = new
            scroll.scrollTo(y: target)
        } else {
            places.lastGlide = .now
            // One curve for the page and the adlibs' room, so nothing pulls against the rest.
            withAnimation(Glide.curve) {
                current = new
                pivot = line
                gone += distance
                scroll.scrollTo(y: target)
            }
        }
        places.target = target
        return true
    }
}

/// One scroll to the next line, measured in Apple Music: a spring of stiffness 169 and
/// damping 23.4. The old line leaves first, the new one 0.05 s after it, and those below one after another.
private enum Glide {
    static let curve = Animation.spring(duration: 0.483, bounce: 0.1)
    static let step = 0.05
    /// The light goes over from line to line much quicker than the page moves.
    static let light = Animation.linear(duration: 0.1)
    static let brighten = Animation.easeOut(duration: 0.35)
    static let length = 1.0
}

/// Holds a line back from the page. Two shifts, equal and opposite: one goes with the
/// page and cancels it, the other does the same later. At rest they add up to nothing.
private struct Trailing: ViewModifier {
    var line: Int
    var pivot: Int
    var gone: CGFloat

    func body(content: Content) -> some View {
        let late = line < pivot ? 0 : Glide.step * Double(min(12, line - pivot + 1))
        content
            .animation(Glide.curve) { $0.offset(y: gone) }
            .animation(Glide.curve.delay(late)) { $0.offset(y: -gone) }
    }
}

private struct LineView: View {
    var line: LyricLine
    /// When the next line starts.
    var until: Double
    var active: Bool
    var size: CGFloat
    var letters: Bool
    var guesses: Bool
    var bounces: Bool
    /// Told the height without the adlib.
    var measured: (CGFloat) -> Void
    @Environment(Player.self) private var player
    /// Where the song was when the light left, from where the raised words settle.
    @State private var left = Moment()
    private static let gap: CGFloat = 26

    private final class Moment { var time = -Double.infinity }

    var body: some View {
        TimelineView(.animation(paused: !active)) { context in
            // The words are one text whatever is being sung, so they can't move or wrap differently.
            let now = active ? player.position(at: context.date) * 1000 : left.time
            let _ = left.time = now
            if line.text.isEmpty {
                dots(now)
            } else {
                let singing = Singing(now: now, start: line.start, end: line.end ?? until, lit: active, raised: active ? 1 : 0, rise: bounces ? size * 0.055 : 0, letters: letters, guesses: guesses)
                VStack(alignment: line.trailing ? .trailing : .leading, spacing: 0) {
                    Self.text(line.text, line.words)
                        .animation(Glide.curve) { $0.textRenderer(singing) }
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { measured($0 + Self.gap) }
                    if let adlib = line.background {
                        // There only while its line is lit, and without its brackets.
                        Self.text(Self.bare(adlib.text), adlib.words.map { LyricWord(start: $0.start, end: $0.end, text: Self.bare($0.text)) })
                            .animation(Glide.curve) { $0.textRenderer(singing) }
                            .font(.title3.bold())
                            .padding(.top, 4)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(height: active ? nil : 0, alignment: .top)
                            .opacity(active ? 0.7 : 0)
                    }
                }
                // Only the words take a tap: between the lines it brings the controls.
                .contentShape(.rect)
                .padding(.bottom, Self.gap)
            }
        }
        .font(.system(size: size, weight: .bold))
        .multilineTextAlignment(line.trailing ? .trailing : .leading)
        .frame(maxWidth: .infinity, alignment: line.trailing ? .trailing : .leading)
        // Leaves the other singer's side free.
        .padding(line.trailing ? .leading : .trailing, 24)
        .scaleEffect(active ? 1 : 0.98, anchor: line.trailing ? .trailing : .leading)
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
        .frame(height: active ? 14 + Self.gap : 0, alignment: .top)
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

/// Draws a lyric line with white sliding over it from left to right as it is sung,
/// and each word rising a little from its start on, as measured in Apple Music.
private struct Singing: TextRenderer {
    /// Playback times in milliseconds.
    var now: Double
    var start: Double
    var end: Double
    /// The white goes out at once when the line is over.
    var lit: Bool
    /// From 1 to 0 while the words settle after that.
    var raised: Double
    /// How far up a sung word goes; 0 keeps the words still.
    var rise: CGFloat
    /// Each letter rises by itself as the white reaches it.
    var letters: Bool
    /// A line without word times is swept from its start to its end; else it lights up whole.
    var guesses: Bool

    /// How far a word is up, 0 to 1, some milliseconds after its start: a spring that doesn't swing.
    private static func lift(_ after: Double) -> Double {
        let t = min(1500, max(0, after)) * 0.0042
        return 1 - (1 + t) * exp(-t)
    }

    private func paint(_ run: Text.Layout.Run, in context: GraphicsContext) {
        guard rise > 0, let word = run[WordTime.self] else { return context.draw(run) }
        let length = word.end - word.start
        // A word that is held goes up letter by letter, a little ahead of the white.
        guard letters || length >= 700 else {
            var whole = context
            whole.translateBy(x: 0, y: -rise * Self.lift(now - word.start) * (lit ? 1 : raised))
            return whole.draw(run)
        }
        for i in run.indices {
            let at = word.start + length * (letters ? 1 : 0.7) * Double(i) / Double(max(1, run.count))
            var letter = context
            letter.translateBy(x: 0, y: -rise * Self.lift(now - at) * (lit ? 1 : raised))
            letter.draw(run[i])
        }
    }

    var animatableData: Double {
        get { raised }
        set { raised = newValue }
    }

    /// None at the sides: lines set to the right would move out by it.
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
                fraction = guesses ? min(1, max(0, (now - start) / max(1, end - start))) : 1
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
                base.opacity = 0.39
                paint(run, in: base)
            }
            guard lit, let first = row.first, let last = row.last else { continue }
            let box = first.typographicBounds.rect.union(last.typographicBounds.rect)
            let rowWidth = row.reduce(CGFloat(0)) { $0 + max(0, $1.typographicBounds.rect.width) }
            let amount = min(rowWidth, max(0, distance - traversed))
            traversed += rowWidth
            guard amount > 0 else { continue }
            var white = context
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
            for run in row { paint(run, in: white) }
        }
    }
}

// MARK: - Queue

/// One long list, as in Apple Music: what was played, the playing song, the modes and what
/// comes next. The playing song itself is drawn by the player, which moves it along (`carried`).
struct QueueView: View {
    @Binding var carried: CGFloat
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    /// Where the playing song's row begins; 0 is its place at the top.
    @State private var top: CGFloat = 0
    /// Until the list is touched, everything is in its place.
    @State private var touched = false
    @State private var lifted: Lifted?
    private static let song: CGFloat = 86
    private static let modes: CGFloat = 116
    private static let row: CGFloat = 57

    /// A song on its way to another place in the queue.
    private struct Lifted {
        var entry: QueueEntry
        var from: Int
        /// On the screen.
        var top: CGFloat
        var moved: CGFloat = 0
        var to: Int
    }

    /// What comes next, with the lifted song where it would land.
    private var rows: [QueueEntry] {
        var rows = player.upcoming
        if let lifted, let i = rows.firstIndex(of: lifted.entry) { rows.insert(rows.remove(at: i), at: min(lifted.to, rows.count)) }
        return rows
    }

    var body: some View {
        GeometryReader { whole in
            let y = max(0, top + Self.song)
            ScrollViewReader { scroll in
                list(whole)
                    .mask {
                        VStack(spacing: 0) {
                            // Rows vanish under the modes once those stick to the top.
                            Color.clear.frame(height: top <= -Self.song ? Self.modes : 0)
                            LinearGradient(stops: [.init(color: .black, location: 0.85), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom)
                        }
                    }
                    .onScrollPhaseChange { _, phase in if phase == .interacting { touched = true } }
                    // What played before waits above, a pull away.
                    .onAppear { scroll.scrollTo("now", anchor: .top) }
                    .onChange(of: player.queueIndex) {
                        withAnimation(touched ? .default : nil) { scroll.scrollTo("now", anchor: .top) }
                    }
                    .accessibilityIdentifier("queue")
            }
            header
                .frame(height: Self.modes, alignment: .top)
                .offset(y: y)
                .mask { Rectangle().frame(width: whole.size.width, height: whole.size.height).position(x: whole.size.width / 2, y: whole.size.height / 2) }
            if let lifted {
                row(lifted.entry, movable: true)
                    .padding(.leading, 32)
                    // Or the names beneath would show between its letters.
                    .background(.regularMaterial)
                    .scaleEffect(1.03)
                    .offset(y: lifted.top - whole.frame(in: .global).minY + lifted.moved)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .sensoryFeedback(.selection, trigger: lifted?.to)
    }

    // shortcut: the list doesn't scroll along at its edges, add it when someone moves songs far
    private func lift(_ entry: QueueEntry, _ way: Handle.Way) {
        switch way {
        case .up(let top):
            guard lifted == nil, let from = player.upcoming.firstIndex(of: entry) else { return }
            lifted = Lifted(entry: entry, from: from, top: top, to: from)
        case .moved(let y):
            guard var now = lifted, now.entry == entry else { return }
            now.moved = y
            now.to = max(0, min(player.upcoming.count - 1, now.from + Int((y / Self.row).rounded())))
            if now.to == lifted?.to { lifted = now } else { withAnimation(.spring(duration: 0.3, bounce: 0)) { lifted = now } }
        case .down:
            guard let now = lifted, now.entry == entry else { return }
            withAnimation(.spring(duration: 0.25, bounce: 0)) {
                lifted?.moved = CGFloat(now.to - now.from) * Self.row
            } completion: {
                if let from = player.upcoming.firstIndex(of: entry), from != now.to { player.move(from, to: now.to) }
                lifted = nil
            }
        }
    }

    private func list(_ whole: GeometryProxy) -> some View {
        let height = whole.size.height
        return List {
            Group {
                if !player.history.isEmpty {
                    Text("History").font(.headline).frame(maxWidth: .infinity, minHeight: 48, maxHeight: 48, alignment: .leading)
                        .listRowInsets(EdgeInsets(top: 0, leading: 32, bottom: 0, trailing: 32))
                    ForEach(player.history.suffix(20)) { row($0) }
                }
                Color.clear.frame(height: Self.song)
                    .listRowInsets(EdgeInsets())
                    // A row of a list doesn't know the names of spaces around the list.
                    .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { move(to: $0 - whole.frame(in: .global).minY) }
                    .onDisappear { move(to: top < height / 2 ? -500 : height + 500) }
                    .id("now")
                    .accessibilityHidden(true)
                Color.clear.frame(height: Self.modes).listRowInsets(EdgeInsets()).accessibilityHidden(true)
                ForEach(rows) { row($0, movable: true).opacity($0.id == lifted?.entry.id ? 0 : 1) }
                    .onDelete { $0.map { rows[$0] }.forEach(player.remove) }
            }
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
        }
        .listStyle(.plain)
        .listRowSpacing(0)
        .environment(\.defaultMinListRowHeight, 1)
        .scrollContentBackground(.hidden)
        .scrollIndicators(.hidden)
        .scrollDisabled(lifted != nil)
        // With few songs to come, the playing one could not reach the top.
        .contentMargins(.bottom, max(30, height - Self.song - Self.modes - CGFloat(player.upcoming.count) * Self.row), for: .scrollContent)
    }

    private func move(to y: CGFloat) {
        guard touched else { return }
        top = y
        carried = y
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 14) {
                mode("Shuffle", player.state.shuffle, player.toggleShuffle) { Image(systemName: "shuffle") }
                mode("Repeat", player.state.repeat != "off", player.cycleRepeat) { Image(systemName: player.state.repeat == "one" ? "repeat.1" : "repeat") }
                mode("AutoPlay", player.state.autoplay, player.toggleAutoplay) { Image(systemName: "infinity") }
                mode("Automix", library.mobile.playback.automix) {
                    library.mobile.playback.automix.toggle()
                    Task { await library.mobile.applyPlayback() }
                } icon: {
                    HStack(spacing: -5) {
                        Circle().strokeBorder(lineWidth: 2).frame(width: 14, height: 14)
                        Circle().frame(width: 14, height: 14)
                    }
                }
            }
            VStack(alignment: .leading, spacing: 1) {
                Text("Continue Playing").font(.headline)
                if let from = player.upcoming.first?.source?.title { Text("From \(from)").font(.footnote).opacity(0.65) }
            }
            .lineLimit(1)
        }
        .padding(.top, 12)
        .padding(.horizontal, 32)
    }

    private func mode(_ name: String, _ on: Bool, _ action: @escaping () -> Void, @ViewBuilder icon: () -> some View) -> some View {
        Button(action: action) {
            icon()
                .font(.body.weight(.semibold))
                .frame(maxWidth: .infinity, minHeight: 39)
                .foregroundStyle(on ? Color.black.opacity(0.65) : .white)
                .background(.white.opacity(on ? 0.85 : 0.15), in: .capsule)
        }
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func row(_ entry: QueueEntry, movable: Bool = false) -> some View {
        HStack(spacing: 0) {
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
                }
                .frame(height: Self.row)
                .contentShape(.rect)
            }
            if movable {
                Handle { lift(entry, $0) }
                    .accessibilityLabel("Move \(entry.track.title)")
                    .accessibilityAction(named: "Move Up") { shift(entry, by: -1) }
                    .accessibilityAction(named: "Move Down") { shift(entry, by: 1) }
            }
        }
        // The handle reaches to the edge of the screen.
        .listRowInsets(EdgeInsets(top: 0, leading: 32, bottom: 0, trailing: movable ? 0 : 32))
    }

    private func shift(_ entry: QueueEntry, by step: Int) {
        if let i = player.upcoming.firstIndex(of: entry) { player.move(i, to: i + step) }
    }

    /// The three lines a song is dragged by.
    private struct Handle: View {
        enum Way {
            /// Taken hold of, with the row's place on the screen.
            case up(CGFloat)
            case moved(CGFloat)
            case down
        }

        var action: (Way) -> Void
        @State private var top: CGFloat = 0

        var body: some View {
            Image(systemName: "line.3.horizontal")
                .opacity(0.5)
                .padding(.trailing, 32)
                .frame(width: 76, height: QueueView.row, alignment: .trailing)
                .contentShape(.rect)
                .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { top = $0 }
                .gesture(Hold { action($0 ?? .up(top)) })
                .accessibilityElement()
                .accessibilityIdentifier("move-song")
        }
    }

    /// Has the finger from the moment it lands, so the list doesn't scroll away with it.
    private struct Hold: UIGestureRecognizerRepresentable {
        /// Nil when the finger lands.
        var action: (Handle.Way?) -> Void

        final class Start: NSObject { var y: CGFloat = 0 }

        func makeCoordinator(converter: CoordinateSpaceConverter) -> Start { Start() }

        func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
            let hold = UILongPressGestureRecognizer()
            hold.minimumPressDuration = 0
            return hold
        }

        func handleUIGestureRecognizerAction(_ hold: UILongPressGestureRecognizer, context: Context) {
            let y = hold.location(in: hold.view?.window).y
            switch hold.state {
            case .began:
                context.coordinator.y = y
                action(nil)
            case .changed: action(.moved(y - context.coordinator.y))
            default: action(.down)
            }
        }
    }
}
