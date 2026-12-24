import SwiftUI
import UIKit

/// The two lines share a gesture and an animation start time.
struct PlayingDetails: View {
    @Environment(Player.self) private var player
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var driver = DetailsController()
    var large: Bool

    var body: some View {
        DetailsSurface(controller: driver, track: player.track, forward: player.forward, large: large, still: still)
            .frame(height: large ? 50 : 38)
            .overlay {
                if let track = player.track {
                    Menu { GoTo(track: track, source: player.source) } label: { Color.clear.contentShape(.rect) }
                        .menuOrder(.fixed)
                        .accessibilityLabel("\(track.title), \(track.artistLine)")
                        .accessibilityIdentifier("song-name")
                }
            }
            .highPriorityGesture(DragGesture(minimumDistance: 12, coordinateSpace: .global)
                .onChanged { value in
                    guard abs(value.translation.width) > abs(value.translation.height) else { return }
                    let x = value.translation.width
                    let neighbor = x < 0 ? player.upcoming.first?.track : player.history.last?.track
                    driver.preview(x, neighbor: neighbor)
                }
                .onEnded { value in
                    let x = value.predictedEndTranslation.width
                    if abs(value.translation.width) > abs(value.translation.height), abs(x) > 100 {
                        let id = player.track?.videoId
                        if x < 0 { player.next() } else { player.back() }
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) { [weak driver = driver] in
                            if driver?.trackID == id { driver?.cancelPreview() }
                        }
                    } else {
                        driver.cancelPreview()
                    }
                })
    }
}

private struct DetailsSurface: UIViewControllerRepresentable {
    let controller: DetailsController
    var track: Track?
    var forward: Bool
    var large: Bool
    var still: Bool

    func makeUIViewController(context: Context) -> DetailsController { controller }

    func sizeThatFits(_ proposal: ProposedViewSize, uiViewController: DetailsController, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 200, height: large ? 50 : 38)
    }

    func updateUIViewController(_ controller: DetailsController, context: Context) {
        controller.configure(track, forward: forward, large: large, still: still)
    }
}

private final class DetailsController: UIViewController {
    private let titleRow = SlidingRow()
    private let artistRow = SlidingRow()
    private(set) var trackID: String?
    private var initialized = false
    private var still = false
    private var large = false

    override func loadView() {
        view = UIView()
        view.backgroundColor = .clear
        view.clipsToBounds = true
        view.addSubview(titleRow)
        view.addSubview(artistRow)
        titleRow.isAccessibilityElement = false
        artistRow.isAccessibilityElement = false
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let bounds = view.bounds
        let spacing: CGFloat = large ? 1 : 0
        let height = max(0, (bounds.height - spacing) / 2)
        titleRow.frame = CGRect(x: 0, y: 0, width: bounds.width, height: height)
        artistRow.frame = CGRect(x: 0, y: height + spacing, width: bounds.width, height: height)
    }

    func configure(_ track: Track?, forward: Bool, large: Bool, still: Bool) {
        loadViewIfNeeded()
        self.still = still
        self.large = large
        view.setNeedsLayout()
        view.layoutIfNeeded()
        titleRow.font = .systemFont(ofSize: large ? 20 : 16, weight: .semibold)
        artistRow.font = .systemFont(ofSize: large ? 20 : 15)
        artistRow.ink = .white.withAlphaComponent(0.6)
        let changed = initialized && trackID != track?.videoId
        let direction: CGFloat = forward ? 1 : -1
        let animated = changed && !still
        if changed { artistRow.finishUnchangedPreview(key: track?.artistLine ?? "") }
        titleRow.set(track?.title ?? "Not Playing", key: track?.videoId ?? "", explicit: track?.explicit ?? false,
                     direction: direction, animated: animated)
        artistRow.set(track?.artistLine ?? "", key: track?.artistLine ?? "", explicit: false,
                      direction: direction, animated: animated)
        trackID = track?.videoId
        initialized = true
    }

    func preview(_ x: CGFloat, neighbor: Track?) {
        let direction: CGFloat = x < 0 ? 1 : -1
        titleRow.preview(neighbor?.title ?? "", key: neighbor?.videoId ?? "", explicit: neighbor?.explicit ?? false,
                         offset: x, direction: direction)
        artistRow.preview(neighbor?.artistLine ?? "", key: neighbor?.artistLine ?? "", explicit: false,
                          offset: x, direction: direction)
    }

    func cancelPreview() {
        titleRow.cancelPreview(animated: !still)
        artistRow.cancelPreview(animated: !still)
    }
}

private final class SlidingRow: UIView {
    var font = UIFont.systemFont(ofSize: 16)
    var ink = UIColor.white
    private var current: UILabel?
    private var currentKey = ""
    private var incoming: UILabel?
    private var incomingKey = ""
    private var previewDirection: CGFloat = 1

    override init(frame: CGRect) {
        super.init(frame: frame)
        clipsToBounds = true
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func layoutSubviews() {
        super.layoutSubviews()
        for label in subviews {
            label.bounds = CGRect(origin: .zero, size: bounds.size)
            label.center = CGPoint(x: bounds.midX, y: bounds.midY)
        }
    }

    private func label(_ text: String, explicit: Bool) -> UILabel {
        let label = UILabel()
        label.numberOfLines = 1
        label.lineBreakMode = .byTruncatingTail
        style(label, text: text, explicit: explicit)
        label.isAccessibilityElement = false
        addSubview(label)
        label.bounds = CGRect(origin: .zero, size: bounds.size)
        label.center = CGPoint(x: bounds.midX, y: bounds.midY)
        return label
    }

    private func style(_ label: UILabel, text: String, explicit: Bool) {
        label.font = font
        label.textColor = ink
        if explicit, let image = UIImage(systemName: "e.square.fill")?.withTintColor(ink, renderingMode: .alwaysOriginal) {
            let attachment = NSTextAttachment()
            attachment.image = image
            attachment.bounds = CGRect(x: 0, y: -2, width: 12, height: 12)
            let value = NSMutableAttributedString(string: text + "  ", attributes: [.font: font, .foregroundColor: ink])
            value.append(NSAttributedString(attachment: attachment))
            label.attributedText = value
        } else {
            label.attributedText = nil
            label.text = text
        }
    }

    private func freeze(_ label: UILabel?) {
        guard let label else { return }
        let transform = label.layer.presentation()?.affineTransform() ?? label.transform
        label.layer.removeAllAnimations()
        label.transform = transform
    }

    func set(_ text: String, key: String, explicit: Bool, direction: CGFloat, animated: Bool) {
        guard let old = current else {
            current = label(text, explicit: explicit)
            currentKey = key
            return
        }
        if key == currentKey {
            style(old, text: text, explicit: explicit)
            return
        }
        layoutIfNeeded()
        freeze(old)
        // Stop the previous transition before installing the next pair of labels.
        for view in subviews where view !== old && view !== incoming {
            view.removeFromSuperview()
        }
        let next: UILabel
        if let incoming, incomingKey == key {
            next = incoming
            freeze(next)
        } else {
            incoming?.removeFromSuperview()
            next = label(text, explicit: explicit)
            next.transform = CGAffineTransform(translationX: direction * bounds.width, y: 0)
        }
        incoming = nil
        current = next
        currentKey = key
        let finish = {
            old.transform = CGAffineTransform(translationX: -direction * self.bounds.width, y: 0)
            next.transform = .identity
        }
        if animated, bounds.width > 0 {
            let oldX = old.transform.tx
            let nextX = next.transform.tx
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            finish()
            for (label, from, to) in [(old, oldX, -direction * bounds.width), (next, nextX, CGFloat(0))] {
                let slide = CABasicAnimation(keyPath: "transform.translation.x")
                slide.fromValue = from
                slide.toValue = to
                slide.duration = 0.45
                slide.beginTime = label.layer.convertTime(CACurrentMediaTime(), from: nil)
                slide.fillMode = .backwards
                slide.timingFunction = CAMediaTimingFunction(controlPoints: 0.20, 0.75, 0.25, 1)
                label.layer.add(slide, forKey: "songSlide")
            }
            CATransaction.commit()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.46) { [weak old] in old?.removeFromSuperview() }
        } else {
            finish()
            old.removeFromSuperview()
        }
    }

    func preview(_ text: String, key: String, explicit: Bool, offset: CGFloat, direction: CGFloat) {
        guard let current else { return }
        if key == currentKey || key.isEmpty {
            incoming?.removeFromSuperview()
            incoming = nil
            current.layer.removeAllAnimations()
            current.transform = .identity
            return
        }
        if incomingKey != key || incoming == nil || previewDirection != direction {
            incoming?.removeFromSuperview()
            incoming = label(text, explicit: explicit)
            incomingKey = key
            previewDirection = direction
        }
        let x = max(-bounds.width, min(bounds.width, offset))
        current.layer.removeAllAnimations()
        current.transform = CGAffineTransform(translationX: x, y: 0)
        incoming?.transform = CGAffineTransform(translationX: direction * bounds.width + x, y: 0)
    }

    func finishUnchangedPreview(key: String) {
        if key == currentKey, incoming != nil { cancelPreview(animated: true) }
    }

    func cancelPreview(animated: Bool) {
        guard let current else { return }
        let preview = incoming
        incoming = nil
        let finish = {
            current.transform = .identity
            if let preview { preview.transform = CGAffineTransform(translationX: self.previewDirection * self.bounds.width, y: 0) }
        }
        if animated {
            UIView.animate(withDuration: 0.25, delay: 0, options: [.curveEaseOut, .beginFromCurrentState, .allowUserInteraction],
                           animations: finish) { _ in preview?.removeFromSuperview() }
        } else {
            finish()
            preview?.removeFromSuperview()
        }
    }
}
